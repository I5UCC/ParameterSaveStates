use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use psstates_core::model::display_avatar;
use psstates_core::{ParamValue, Store};
use psstates_vrchat::discovery::Discovery;
use psstates_vrchat::osc::OscSender;
use psstates_vrchat::oscquery::OscQueryClient;
use tokio::runtime::Handle;

use crate::notices::NoticeLog;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarRef {
    pub id: String,
    pub name: Option<String>,
}

impl AvatarRef {
    pub fn display(&self) -> String {
        display_avatar(&self.id, self.name.as_deref())
    }

    /// Name if known, otherwise the id.
    pub fn short(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub vrchat_instance: Option<String>,
    pub current_avatar: Option<AvatarRef>,
    pub previous_avatar: Option<AvatarRef>,
    /// Port we receive OSC on.
    pub osc_port: u16,
    /// Port of our OSCQuery server.
    pub oscquery_port: u16,
    pub osc_target: Option<SocketAddr>,
    pub busy: Option<String>,
    /// Incremented whenever the status or stored data changes, so views know
    /// when to reload cached data.
    pub revision: u64,
    pub discovery_error: Option<String>,
}

impl Status {
    pub fn connected(&self) -> bool {
        self.vrchat_instance.is_some()
    }
}

#[derive(Default)]
pub(crate) enum Connection {
    #[default]
    Idle,
    Connecting,
    Connected {
        instance: String,
        client: OscQueryClient,
    },
}

impl Connection {
    pub(crate) fn instance(&self) -> Option<&str> {
        match self {
            Connection::Connected { instance, .. } => Some(instance),
            _ => None,
        }
    }

    pub(crate) fn client(&self) -> Option<&OscQueryClient> {
        match self {
            Connection::Connected { client, .. } => Some(client),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct ParamCache {
    pub(crate) current: HashMap<String, ParamValue>,
    pub(crate) previous: HashMap<String, ParamValue>,
}

pub(crate) type ChangeCallback = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct Inner {
    pub(crate) store: Store,
    pub(crate) rt: Handle,
    pub(crate) sender: OscSender,
    pub(crate) status: RwLock<Status>,
    pub(crate) connection: RwLock<Connection>,
    pub(crate) cache: Mutex<ParamCache>,
    pub(crate) notices: Mutex<NoticeLog>,
    pub(crate) on_change: RwLock<Vec<ChangeCallback>>,
    pub(crate) discovery: Mutex<Option<Discovery>>,
    /// VRChat instances seen via mDNS. They stay known until VRChat says goodbye
    /// or stops answering, so a failed connection attempt can be retried.
    pub(crate) known: Mutex<HashMap<String, Vec<SocketAddr>>>,
}

pub(crate) fn read<T>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}
pub(crate) fn write<T>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(|e| e.into_inner())
}
pub(crate) fn lock<T>(l: &Mutex<T>) -> MutexGuard<'_, T> {
    l.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    pub(crate) fn notify(&self) {
        let callbacks = read(&self.on_change).clone();
        for cb in callbacks {
            cb();
        }
    }

    /// The only way to change the status: `f` returns whether it changed
    /// anything, and only then the revision is bumped and views are notified.
    pub(crate) fn update_status(&self, f: impl FnOnce(&mut Status) -> bool) -> bool {
        let changed = {
            let mut st = write(&self.status);
            let changed = f(&mut st);
            if changed {
                st.revision += 1;
            }
            changed
        };
        if changed {
            self.notify();
        }
        changed
    }

    pub(crate) fn bump_revision(&self) {
        self.update_status(|_| true);
    }

    pub(crate) fn set_busy(&self, busy: Option<&str>) {
        self.update_status(|st| {
            st.busy = busy.map(str::to_string);
            true
        });
    }

    pub(crate) fn current_avatar_id(&self) -> Option<String> {
        read(&self.status)
            .current_avatar
            .as_ref()
            .map(|a| a.id.clone())
    }

    pub(crate) fn require_current_avatar(&self) -> anyhow::Result<String> {
        self.current_avatar_id()
            .ok_or_else(|| anyhow::anyhow!("No current avatar detected"))
    }

    pub(crate) fn client(&self) -> Option<OscQueryClient> {
        read(&self.connection).client().cloned()
    }

    /// For store I/O inside async operations: runs `f` on the blocking pool.
    pub(crate) async fn with_store<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Store) -> T + Send + 'static,
    ) -> T {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || f(&store))
            .await
            .unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()))
    }

    pub(crate) fn refresh_discovery(&self) {
        if let Some(d) = lock(&self.discovery).as_ref() {
            if let Err(e) = d.refresh() {
                tracing::warn!("mDNS refresh failed: {e:#}");
            }
        }
    }
}
