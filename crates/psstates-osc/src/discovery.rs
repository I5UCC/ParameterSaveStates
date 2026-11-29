//! mDNS advertising (so VRChat finds us) and browsing (so we find VRChat).
//!
//! VRChat ignores unsolicited mDNS announcements. It only notices our service
//! when it sees a multicast *response* that lists it, which happens when we
//! query for `_oscjson._tcp` and our own advertiser answers. Two mdns-sd
//! behaviours (RFC 6762) can swallow that answer:
//!
//! * A service only answers queries once its probing is done (~1 s after
//!   registering), so a browse started right after registering gets no answer.
//! * A browsing daemon lists the records it has cached, including our own, as
//!   known answers, and the responder then suppresses them. Re-browsing on the
//!   same daemon therefore never makes VRChat see us again.
//!
//! So advertising and browsing use separate daemons. The browsing daemon is
//! replaced with a fresh one (empty cache) on every [`Discovery::refresh`],
//! and the first fresh browse happens once our service has been announced.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use mdns_sd::{DaemonEvent, ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::mpsc;

use crate::VRCHAT_INSTANCE_PREFIX;

pub const OSC_SERVICE_TYPE: &str = "_osc._udp.local.";
pub const OSCQUERY_SERVICE_TYPE: &str = "_oscjson._tcp.local.";

/// After our OSCQuery service is first announced, wait this long (so every
/// interface has finished announcing) before the browse that VRChat will see.
const ANNOUNCED_SETTLE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryEvent {
    /// A VRChat OSCQuery service was resolved. Addresses are ordered by
    /// preference (loopback first).
    Found {
        instance: String,
        addrs: Vec<SocketAddr>,
    },
    /// A VRChat OSCQuery service went away.
    Lost { instance: String },
}

/// Extracts the instance name from a full mDNS service name.
fn instance_name(fullname: &str) -> &str {
    fullname
        .strip_suffix(OSCQUERY_SERVICE_TYPE)
        .map(|s| s.trim_end_matches('.'))
        .unwrap_or(fullname)
}

fn is_vrchat(instance: &str) -> bool {
    instance.starts_with(VRCHAT_INSTANCE_PREFIX)
}

fn sort_addrs(mut addrs: Vec<IpAddr>, port: u16) -> Vec<SocketAddr> {
    addrs.sort_by_key(|ip| (!ip.is_loopback(), !ip.is_ipv4()));
    addrs.dedup();
    addrs
        .into_iter()
        .map(|ip| SocketAddr::new(ip, port))
        .collect()
}

pub struct Discovery {
    /// Advertises our services; never browses, so its cache stays out of
    /// the known-answer lists of our queries.
    advertiser: ServiceDaemon,
    registered: Vec<String>,
    browser: Arc<Browser>,
}

/// The replaceable browsing daemon.
struct Browser {
    daemon: Mutex<Option<ServiceDaemon>>,
    events: mpsc::UnboundedSender<DiscoveryEvent>,
}

impl Discovery {
    /// Advertises our OSC and OSCQuery services and starts browsing for VRChat.
    pub fn start(
        instance: &str,
        osc_port: u16,
        oscquery_port: u16,
        events: mpsc::UnboundedSender<DiscoveryEvent>,
    ) -> Result<Self> {
        let advertiser = ServiceDaemon::new().context("Failed to start mDNS daemon")?;
        let monitor = advertiser
            .monitor()
            .context("Failed to monitor mDNS daemon")?;
        let host = format!("psstates-{}.local.", std::process::id());
        let mut registered = Vec::new();
        for (ty, port) in [
            (OSC_SERVICE_TYPE, osc_port),
            (OSCQUERY_SERVICE_TYPE, oscquery_port),
        ] {
            let info = ServiceInfo::new(
                ty,
                instance,
                &host,
                "",
                port,
                None::<std::collections::HashMap<String, String>>,
            )
            .context("Invalid mDNS service info")?
            .enable_addr_auto();
            registered.push(info.get_fullname().to_string());
            advertiser
                .register(info)
                .with_context(|| format!("Failed to advertise {ty}"))?;
        }
        let browser = Arc::new(Browser {
            daemon: Mutex::new(None),
            events,
        });
        // Browse right away so we find VRChat quickly. VRChat can't see us
        // from this browse yet (our service is still probing).
        browser.restart()?;
        let oscquery_fullname = registered[1].clone();
        let b = browser.clone();
        std::thread::Builder::new()
            .name("mdns-announced".into())
            .spawn(move || {
                while let Ok(event) = monitor.recv() {
                    if matches!(&event, DaemonEvent::Announce(name, _) if *name == oscquery_fullname)
                    {
                        std::thread::sleep(ANNOUNCED_SETTLE);
                        tracing::debug!("{oscquery_fullname} announced, browsing again");
                        if let Err(e) = b.restart() {
                            tracing::warn!("mDNS browse failed: {e:#}");
                        }
                        break;
                    }
                }
            })
            .context("Failed to spawn mDNS monitor thread")?;
        Ok(Self {
            advertiser,
            registered,
            browser,
        })
    }

    /// Browses again with a fresh daemon. This re-queries the network for
    /// VRChat instances and makes VRChat see our service again.
    pub fn refresh(&self) -> Result<()> {
        self.browser.restart()
    }

    pub fn shutdown(&self) {
        for name in &self.registered {
            let _ = self.advertiser.unregister(name);
        }
        let _ = self.advertiser.shutdown();
        if let Some(old) = self
            .browser
            .daemon
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = old.shutdown();
        }
    }
}

impl Browser {
    /// Replaces the browsing daemon with a fresh one and starts browsing.
    fn restart(&self) -> Result<()> {
        let daemon = ServiceDaemon::new().context("Failed to start mDNS daemon")?;
        let receiver = daemon
            .browse(OSCQUERY_SERVICE_TYPE)
            .context("Failed to browse for OSCQuery services")?;
        let old = self
            .daemon
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(daemon);
        if let Some(old) = old {
            // Its browse thread ends once the daemon is gone.
            let _ = old.shutdown();
        }
        let events = self.events.clone();
        std::thread::Builder::new()
            .name("mdns-browse".into())
            .spawn(move || {
                while let Ok(event) = receiver.recv() {
                    let out = match event {
                        ServiceEvent::ServiceResolved(info) => {
                            let instance = instance_name(info.get_fullname()).to_string();
                            if !is_vrchat(&instance) {
                                continue;
                            }
                            let addrs = sort_addrs(
                                info.get_addresses().iter().copied().collect(),
                                info.get_port(),
                            );
                            tracing::info!("Found {instance} at {addrs:?}");
                            DiscoveryEvent::Found { instance, addrs }
                        }
                        ServiceEvent::ServiceRemoved(_, fullname) => {
                            let instance = instance_name(&fullname).to_string();
                            if !is_vrchat(&instance) {
                                continue;
                            }
                            tracing::info!("Lost {instance}");
                            DiscoveryEvent::Lost { instance }
                        }
                        ServiceEvent::SearchStopped(_) => break,
                        _ => continue,
                    };
                    if events.send(out).is_err() {
                        break;
                    }
                }
            })
            .context("Failed to spawn mDNS browse thread")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn names_and_addr_order() {
        assert_eq!(
            instance_name("VRChat-Client-ABC123._oscjson._tcp.local."),
            "VRChat-Client-ABC123"
        );
        assert!(is_vrchat("VRChat-Client-ABC123"));
        assert!(!is_vrchat("VRCParameterSaveStates"));
        let addrs = sort_addrs(
            vec![
                IpAddr::V4(Ipv4Addr::new(192, 168, 1, 2)),
                IpAddr::V4(Ipv4Addr::LOCALHOST),
            ],
            80,
        );
        assert_eq!(addrs[0].ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
}
