use std::sync::Arc;

use psstates_service::Service;
use psstates_ui::VrControl;

use crate::Sender;

#[cfg(feature = "openvr")]
pub struct VrIntegration(psstates_vr::VrHandle);

#[cfg(feature = "openvr")]
impl VrIntegration {
    pub fn start(service: &Service, send: &Sender) -> Self {
        let send = send.clone();
        Self(psstates_vr::spawn(
            service.clone(),
            psstates_vr::VrOptions::default(),
            move |n| {
                if n == psstates_vr::VrNotification::Quit {
                    send(crate::AppCommand::VrQuit);
                }
            },
        ))
    }

    pub fn control(&self) -> Option<Arc<dyn VrControl>> {
        Some(self.0.control())
    }

    pub fn connected_at_startup(&self) -> bool {
        self.0.wait_connected(std::time::Duration::from_secs(3))
    }

    pub fn connected(&self) -> bool {
        self.0.state().connected
    }

    pub fn shutdown(&self) {
        self.0.shutdown();
    }
}

#[cfg(not(feature = "openvr"))]
pub struct VrIntegration;

#[cfg(not(feature = "openvr"))]
impl VrIntegration {
    pub fn start(_service: &Service, _send: &Sender) -> Self {
        Self
    }

    pub fn control(&self) -> Option<Arc<dyn VrControl>> {
        None
    }

    pub fn connected_at_startup(&self) -> bool {
        false
    }

    pub fn connected(&self) -> bool {
        false
    }

    pub fn shutdown(&self) {}
}
