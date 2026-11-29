pub mod discovery;
pub mod osc;
pub mod oscquery;
pub mod server;

pub const SERVICE_NAME: &str = "VRCParameterSaveStates";

pub const VRCHAT_INSTANCE_PREFIX: &str = "VRChat-Client";

/// Used if HOST_INFO is unavailable.
pub const VRCHAT_DEFAULT_OSC_PORT: u16 = 9000;
