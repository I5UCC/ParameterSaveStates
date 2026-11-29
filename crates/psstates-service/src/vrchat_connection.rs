use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use psstates_vrchat::discovery::DiscoveryEvent;
use psstates_vrchat::osc::IncomingMessage;
use psstates_vrchat::oscquery::{HostInfo, OscQueryClient};
use psstates_vrchat::VRCHAT_DEFAULT_OSC_PORT;
use tokio::sync::mpsc;

use crate::notices::NoticeLevel;
use crate::state::{lock, read, write, Connection, Inner};
use crate::Service;

const HEALTH_INTERVAL: Duration = Duration::from_secs(5);
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
/// While not connected, mDNS is queried again every this many retry ticks.
const REFRESH_EVERY_TICKS: u32 = 5;

pub(crate) async fn event_loop(
    inner: Arc<Inner>,
    mut osc_rx: mpsc::UnboundedReceiver<IncomingMessage>,
    mut disc_rx: mpsc::UnboundedReceiver<DiscoveryEvent>,
) {
    let mut health = tokio::time::interval(HEALTH_INTERVAL);
    health.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut retry = tokio::time::interval(RETRY_INTERVAL);
    retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut failures = 0u32;
    let mut idle_ticks = 0u32;
    loop {
        tokio::select! {
            Some(msg) = osc_rx.recv() => inner.handle_osc(msg),
            Some(ev) = disc_rx.recv() => inner.handle_discovery(ev),
            _ = health.tick() => inner.health_check(&mut failures).await,
            _ = retry.tick() => inner.retry_tick(&mut idle_ticks).await,
            else => break,
        }
    }
}

impl Service {
    pub fn reconnect(&self) {
        let inner = self.inner.clone();
        self.inner.rt.spawn(async move { inner.reconnect() });
    }
}

impl Inner {
    pub(crate) fn handle_discovery(self: &Arc<Self>, ev: DiscoveryEvent) {
        match ev {
            DiscoveryEvent::Found { instance, addrs } => {
                lock(&self.known).insert(instance, addrs);
                self.spawn_connect();
            }
            DiscoveryEvent::Lost { instance } => {
                lock(&self.known).remove(&instance);
                if self.connected_instance().as_deref() == Some(instance.as_str()) {
                    self.disconnect("VRChat disconnected");
                }
            }
        }
    }

    fn connected_instance(&self) -> Option<String> {
        read(&self.connection).instance().map(str::to_string)
    }

    /// VRChat announces itself via mDNS slightly before its OSCQuery HTTP server
    /// answers, so a single attempt is not enough; [`Inner::retry_tick`] keeps
    /// calling this until a connection is established.
    fn spawn_connect(self: &Arc<Self>) {
        if lock(&self.known).is_empty() {
            return;
        }
        {
            let mut conn = write(&self.connection);
            if !matches!(*conn, Connection::Idle) {
                return;
            }
            *conn = Connection::Connecting;
        }
        let me = self.clone();
        self.rt.spawn(async move {
            me.connect_known().await;
            let mut conn = write(&me.connection);
            if matches!(*conn, Connection::Connecting) {
                *conn = Connection::Idle;
            }
        });
    }

    async fn connect_known(self: &Arc<Self>) {
        let candidates: Vec<(String, Vec<SocketAddr>)> = lock(&self.known)
            .iter()
            .map(|(instance, addrs)| (instance.clone(), addrs.clone()))
            .collect();
        for (instance, addrs) in candidates {
            for addr in addrs {
                let client = OscQueryClient::new(addr);
                match client.host_info().await {
                    Ok(info) => {
                        self.connect(instance, client, info).await;
                        return;
                    }
                    Err(e) => tracing::debug!("{instance} not reachable at {addr}: {e:#}"),
                }
            }
        }
    }

    async fn connect(self: &Arc<Self>, instance: String, client: OscQueryClient, info: HostInfo) {
        let ip = info
            .osc_ip
            .parse::<IpAddr>()
            .ok()
            .filter(|ip| !ip.is_unspecified())
            .unwrap_or_else(|| client.addr().ip());
        let port = if info.osc_port != 0 {
            info.osc_port
        } else {
            VRCHAT_DEFAULT_OSC_PORT
        };
        let target = SocketAddr::new(ip, port);
        self.sender.set_target(target);
        *write(&self.connection) = Connection::Connected {
            instance: instance.clone(),
            client: client.clone(),
        };
        self.update_status(|st| {
            st.vrchat_instance = Some(instance.clone());
            st.osc_target = Some(target);
            true
        });
        self.push_notice(NoticeLevel::Info, format!("Connected to {instance}"));

        match client.current_avatar_id().await {
            Ok(Some(id)) => self.on_avatar_change(id, true),
            Ok(None) => {}
            Err(e) => tracing::warn!("Could not read current avatar: {e:#}"),
        }
    }

    /// Leaves an attempt that is still connecting alone, so it can't be
    /// duplicated by the next one.
    pub(crate) fn disconnect(&self, reason: &str) {
        let had = {
            let mut conn = write(&self.connection);
            let had = matches!(*conn, Connection::Connected { .. });
            if had {
                *conn = Connection::Idle;
            }
            had
        };
        self.update_status(|st| st.vrchat_instance.take().is_some());
        if had {
            self.push_notice(NoticeLevel::Info, reason.to_string());
        }
    }

    fn reconnect(self: &Arc<Self>) {
        self.disconnect("Reconnecting...");
        self.refresh_discovery();
        // Instances we already know about can be tried right away.
        self.spawn_connect();
    }

    pub(crate) async fn health_check(&self, failures: &mut u32) {
        let Some(client) = self.client() else {
            *failures = 0;
            return;
        };
        match client.host_info().await {
            Ok(_) => *failures = 0,
            Err(e) => {
                *failures += 1;
                tracing::debug!("VRChat health check failed ({failures}): {e:#}");
                if *failures >= 2 {
                    *failures = 0;
                    // Forget the instance; mDNS brings it back if it is still there.
                    if let Some(instance) = self.connected_instance() {
                        lock(&self.known).remove(&instance);
                    }
                    self.disconnect("Lost connection to VRChat");
                    self.refresh_discovery();
                }
            }
        }
    }

    async fn retry_tick(self: &Arc<Self>, idle_ticks: &mut u32) {
        let Some(client) = self.client() else {
            *idle_ticks += 1;
            self.spawn_connect();
            if idle_ticks.is_multiple_of(REFRESH_EVERY_TICKS) {
                self.refresh_discovery();
            }
            return;
        };
        *idle_ticks = 0;
        if self.current_avatar_id().is_none() {
            match client.current_avatar_id().await {
                Ok(Some(id)) => self.on_avatar_change(id, true),
                Ok(None) => {}
                Err(e) => tracing::debug!("Could not read current avatar: {e:#}"),
            }
        }
    }
}
