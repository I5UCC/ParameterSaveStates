use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use psstates_core::model::FixedParam;
use psstates_core::{ParamValue, Store};
use psstates_vrchat::discovery::DiscoveryEvent;
use psstates_vrchat::osc::IncomingMessage;
use psstates_vrchat::oscquery::{OscQueryClient, OscQueryNode, ACCESS_READ, ACCESS_READ_WRITE};
use psstates_vrchat::server::{host_info, serve_oscquery};

use crate::state::{read, write, Connection};
use crate::{Notice, NoticeLevel, Scope, Service};

fn service() -> (tokio::runtime::Runtime, Service, tempfile::TempDir) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    // No mDNS: a VRChat running on the developer machine must not interfere.
    let svc = Service::start_with(rt.handle().clone(), store, false).unwrap();
    (rt, svc, dir)
}

/// Runs a fire-and-forget use case and returns the notice it reports.
fn run(svc: &Service, use_case: impl FnOnce(&Service)) -> Notice {
    let mut cursor = svc.notice_cursor();
    use_case(svc);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(notice) = svc.notices_since(&mut cursor).pop() {
            return notice;
        }
        assert!(Instant::now() < deadline, "use case reported nothing");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(12);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const FAKE_INSTANCE: &str = "VRChat-Client-FAKE";

/// Tells the service that VRChat is at `addr`, as mDNS discovery would.
fn announce(svc: &Service, addr: SocketAddr) {
    let inner = svc.inner.clone();
    svc.inner.rt.block_on(async move {
        inner.handle_discovery(DiscoveryEvent::Found {
            instance: FAKE_INSTANCE.into(),
            addrs: vec![addr],
        });
    });
}

/// A stand-in for VRChat: an OSCQuery server describing the loaded avatar,
/// and a UDP socket receiving the OSC messages the service sends. It runs on
/// its own runtime, so dropping it makes VRChat go away.
struct FakeVrchat {
    rt: tokio::runtime::Runtime,
    addr: SocketAddr,
    osc: UdpSocket,
}

impl FakeVrchat {
    fn start(avatar_id: &str, avatar_name: &str, params: &[(&str, ParamValue)]) -> Self {
        Self::start_at(
            (Ipv4Addr::LOCALHOST, 0).into(),
            avatar_id,
            avatar_name,
            params,
        )
    }

    fn start_at(
        addr: SocketAddr,
        avatar_id: &str,
        avatar_name: &str,
        params: &[(&str, ParamValue)],
    ) -> Self {
        let osc = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        osc.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let osc_port = osc.local_addr().unwrap().port();

        let mut tree = OscQueryNode::container("/");
        let mut leaf = |path: &str, access, tag: &str, value: serde_json::Value| {
            let node = OscQueryNode {
                full_path: path.into(),
                access: Some(access),
                osc_type: Some(tag.into()),
                value: Some(vec![value]),
                ..Default::default()
            };
            tree.insert(path, node);
        };
        leaf("/avatar/change", ACCESS_READ_WRITE, "s", avatar_id.into());
        leaf("/avatar/name", ACCESS_READ, "s", avatar_name.into());
        for (name, value) in params {
            let json = match *value {
                ParamValue::Float(f) => f.into(),
                ParamValue::Int(i) => i.into(),
                ParamValue::Bool(b) => b.into(),
            };
            let path = format!("/avatar/parameters/{name}");
            leaf(&path, ACCESS_READ_WRITE, value.param_type().osc_tag(), json);
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let addr = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
            let addr = listener.local_addr().unwrap();
            serve_oscquery(listener, host_info(FAKE_INSTANCE, osc_port), tree);
            addr
        });
        Self { rt, addr, osc }
    }

    /// Announces VRChat to the service, as mDNS would, and waits until the
    /// service is connected with the fake's avatar loaded.
    fn connect(&self, svc: &Service) {
        announce(svc, self.addr);
        wait_until("the service is connected", || {
            let st = svc.status();
            st.connected() && st.current_avatar.is_some()
        });
    }

    /// The next `count` OSC messages the service sent, in order.
    fn received(&self, count: usize) -> Vec<(String, ParamValue)> {
        let mut buf = [0u8; 1024];
        (0..count)
            .map(|_| {
                let (n, _) = self
                    .osc
                    .recv_from(&mut buf)
                    .expect("expected an OSC message");
                match rosc::decoder::decode_udp(&buf[..n]).unwrap().1 {
                    rosc::OscPacket::Message(m) => {
                        let msg = IncomingMessage {
                            addr: m.addr,
                            args: m.args,
                        };
                        let value = msg.param_value().expect("a parameter value");
                        (msg.addr, value)
                    }
                    other => panic!("unexpected {other:?}"),
                }
            })
            .collect()
    }

    fn go_away(self) {
        self.rt.shutdown_background();
    }
}

#[test]
fn saving_reads_the_parameters_from_vrchat() {
    let (_rt, svc, _dir) = service();
    let vrchat = FakeVrchat::start(
        "avtr_fake",
        "Fake",
        &[
            ("Hue", ParamValue::Float(0.5)),
            ("Mode", ParamValue::Int(2)),
            ("FT/On", ParamValue::Bool(true)),
        ],
    );
    vrchat.connect(&svc);

    let saved = run(&svc, |s| s.save_profile(Some("Snapshot".into())));
    assert_eq!(saved.text, "Saved profile 'Snapshot' (3 parameters)");
    let profile = svc
        .store()
        .avatar("avtr_fake")
        .unwrap()
        .find_profile("Snapshot")
        .unwrap()
        .clone();
    assert_eq!(
        profile.parameters,
        BTreeMap::from([
            ("/avatar/parameters/FT/On".into(), ParamValue::Bool(true)),
            ("/avatar/parameters/Hue".into(), ParamValue::Float(0.5)),
            ("/avatar/parameters/Mode".into(), ParamValue::Int(2)),
        ])
    );

    let overridden = run(&svc, |s| s.override_profile("Snapshot".into()));
    assert_eq!(
        overridden.text,
        "Overrode profile 'Snapshot' (3 parameters)"
    );
    assert!(svc.status().busy.is_none());
}

#[test]
fn saving_without_vrchat_fails() {
    let (_rt, svc, _dir) = service();
    svc.inner.on_avatar_change("avtr_a".into(), false);
    let notice = run(&svc, |s| s.save_profile(None));
    assert_eq!(notice.level, NoticeLevel::Error);
    assert!(svc.store().avatar("avtr_a").unwrap().profiles.is_empty());
}

#[test]
fn applying_sends_the_profile_without_excluded_plus_fixed_parameters() {
    let (_rt, svc, _dir) = service();
    let vrchat = FakeVrchat::start("avtr_fake", "Fake", &[]);
    vrchat.connect(&svc);
    let store = &svc.inner.store;
    store
        .update_avatar("avtr_fake", |a| {
            a.fixed_parameters = vec![FixedParam::new("Glasses", ParamValue::Bool(true))];
            a.add_profile(
                Some("Outfit"),
                BTreeMap::from([
                    ("/avatar/parameters/Hue".into(), ParamValue::Float(0.25)),
                    ("/avatar/parameters/Mode".into(), ParamValue::Int(3)),
                    ("/avatar/parameters/FT/Eyes".into(), ParamValue::Float(1.0)),
                ]),
            )
        })
        .unwrap();
    store
        .update_settings(|s| {
            s.excluded_parameters = vec!["Eyes".into()];
            Ok(())
        })
        .unwrap();

    let applied = run(&svc, |s| s.apply_profile("Outfit".into()));
    assert_eq!(
        applied.text,
        "Applied 'Outfit': 2 parameter(s), 1 excluded, 1 fixed"
    );
    assert_eq!(
        vrchat.received(3),
        [
            ("/avatar/parameters/Hue".into(), ParamValue::Float(0.25)),
            ("/avatar/parameters/Mode".into(), ParamValue::Int(3)),
            ("/avatar/parameters/Glasses".into(), ParamValue::Bool(true)),
        ]
    );
}

#[test]
fn profiles_are_copied_from_the_previous_avatar() {
    let (_rt, svc, _dir) = service();
    let nothing_yet = run(&svc, Service::copy_from_previous);
    assert_eq!(nothing_yet.level, NoticeLevel::Error);

    svc.inner
        .store
        .update_avatar("avtr_a", |a| {
            a.add_profile(Some("Casual"), Default::default())?;
            a.add_profile(Some("Dance"), Default::default())
        })
        .unwrap();
    svc.inner.on_avatar_change("avtr_a".into(), false);
    svc.inner.on_avatar_change("avtr_b".into(), false);

    let copied = run(&svc, Service::copy_from_previous);
    assert!(
        copied.text.starts_with("Copied 2 profile(s)"),
        "{}",
        copied.text
    );
    assert_eq!(
        svc.store().avatar("avtr_b").unwrap().profile_names(),
        ["Casual", "Dance"]
    );
}

#[test]
fn avatar_name_is_only_stored_for_the_avatar_vrchat_has_loaded() {
    let (_rt, svc, _dir) = service();
    let vrchat = FakeVrchat::start("avtr_fake", "Fake Avatar", &[]);
    vrchat.connect(&svc);
    wait_until("the avatar name is known", || {
        svc.status().current_avatar.and_then(|a| a.name).as_deref() == Some("Fake Avatar")
    });
    assert_eq!(
        svc.store().avatar("avtr_fake").unwrap().name.as_deref(),
        Some("Fake Avatar")
    );

    // VRChat still reports avtr_fake, so its name must not be taken for avtr_other.
    svc.inner.on_avatar_change("avtr_other".into(), false);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(svc.status().current_avatar.unwrap().name, None);
    assert_eq!(svc.store().avatar("avtr_other").unwrap().name, None);
}

#[test]
fn losing_vrchat_disconnects() {
    let (rt, svc, _dir) = service();
    let vrchat = FakeVrchat::start("avtr_fake", "Fake", &[]);
    vrchat.connect(&svc);
    vrchat.go_away();

    let mut cursor = svc.notice_cursor();
    let mut failures = 0;
    rt.block_on(async {
        svc.inner.health_check(&mut failures).await;
        svc.inner.health_check(&mut failures).await;
    });
    assert!(!svc.status().connected());
    let notices: Vec<_> = svc
        .notices_since(&mut cursor)
        .into_iter()
        .map(|n| n.text)
        .collect();
    assert!(
        notices.iter().any(|t| t == "Lost connection to VRChat"),
        "{notices:?}"
    );
}

#[test]
fn managing_profiles_works_on_the_current_avatar() {
    let (_rt, svc, _dir) = service();
    svc.preview("VRChat-Client-T", "avtr_a", "A");
    svc.inner
        .store
        .update_avatar("avtr_a", |a| a.add_profile(Some("Old"), Default::default()))
        .unwrap();

    let notice = run(&svc, |s| s.rename_profile("Old".into(), "New".into()));
    assert_eq!(
        (notice.level, notice.text.as_str()),
        (NoticeLevel::Success, "Renamed to 'New'")
    );
    assert!(svc
        .store()
        .avatar("avtr_a")
        .unwrap()
        .find_profile("New")
        .is_some());

    let notice = run(&svc, |s| s.delete_profile("Missing".into()));
    assert_eq!(notice.level, NoticeLevel::Error);
}

#[test]
fn parameter_settings_are_saved_for_their_scope() {
    let (_rt, svc, _dir) = service();
    run(&svc, |s| {
        s.save_excluded_parameters(Scope::AllAvatars, vec!["Global".into()])
    });
    run(&svc, |s| {
        s.save_auto_sync_parameters(Scope::Avatar("avtr_a".into()), vec!["Hue".into()])
    });

    assert_eq!(
        svc.store().settings().unwrap().excluded_parameters,
        ["Global"]
    );
    assert!(svc
        .store()
        .settings()
        .unwrap()
        .auto_sync_parameters
        .is_empty());
    assert_eq!(
        svc.store().avatar("avtr_a").unwrap().auto_sync_parameters,
        ["Hue"]
    );
}

#[test]
fn backup_restores_deleted_avatar_data() {
    let (_rt, svc, _dir) = service();
    svc.inner
        .store
        .update_avatar("avtr_a", |a| {
            a.add_profile(Some("Casual"), Default::default())
        })
        .unwrap();
    let out = tempfile::tempdir().unwrap();
    let backup = out.path().join("backup.zip");

    let export = run(&svc, |s| s.export_backup(backup.clone()));
    assert_eq!(export.level, NoticeLevel::Success, "{}", export.text);
    run(&svc, |s| s.delete_avatar_data("avtr_a".into()));
    assert!(svc.store().avatar("avtr_a").unwrap().profiles.is_empty());

    let import = run(&svc, |s| s.import_backup(backup.clone()));
    assert_eq!(import.level, NoticeLevel::Success, "{}", import.text);
    assert!(svc
        .store()
        .avatar("avtr_a")
        .unwrap()
        .find_profile("Casual")
        .is_some());
}

#[test]
fn legacy_import_only_accepts_old_profiles_folders() {
    let (_rt, svc, _dir) = service();
    let unrelated = tempfile::tempdir().unwrap();
    let rejected = run(&svc, |s| s.import_legacy_data(unrelated.path().into()));
    assert_eq!(rejected.level, NoticeLevel::Error);
    assert!(!svc.store().settings().unwrap().legacy_import_prompted);

    let legacy = tempfile::tempdir().unwrap();
    std::fs::write(
        legacy.path().join("AutoSync.json"),
        r#"{ "parameterNames": ["Hue"] }"#,
    )
    .unwrap();
    let avatar = legacy.path().join("avtr_1111");
    std::fs::create_dir(&avatar).unwrap();
    std::fs::write(
        avatar.join("1_Casual"),
        r#"{ "/avatar/parameters/Mode": { "Item1": "3", "Item2": "i" } }"#,
    )
    .unwrap();

    let imported = run(&svc, |s| s.import_legacy_data(legacy.path().into()));
    assert!(
        imported
            .text
            .starts_with("Imported 1 profile(s) for 1 avatar(s)"),
        "{}",
        imported.text
    );
    let settings = svc.store().settings().unwrap();
    assert!(settings.legacy_import_prompted);
    assert_eq!(settings.auto_sync_parameters, ["Hue"]);
    assert!(svc
        .store()
        .avatar("avtr_1111")
        .unwrap()
        .find_profile("Casual")
        .is_some());
}

#[test]
fn direct_store_writes_bump_the_revision() {
    let (_rt, svc, _dir) = service();
    let before = svc.status().revision;
    svc.inner
        .store
        .update_avatar("avtr_a", |a| a.add_profile(Some("A"), Default::default()))
        .unwrap();
    assert!(svc.status().revision > before);
}

#[test]
fn repeated_avatar_change_does_not_bump_the_revision() {
    let (_rt, svc, _dir) = service();
    svc.inner.on_avatar_change("avtr_a".into(), false);
    let revision = svc.status().revision;
    svc.inner.on_avatar_change("avtr_a".into(), false);
    assert_eq!(svc.status().revision, revision);
}

#[test]
fn disconnect_only_drops_an_established_connection() {
    let (_rt, svc, _dir) = service();
    let inner = &svc.inner;

    *write(&inner.connection) = Connection::Connecting;
    inner.disconnect("test");
    assert!(matches!(*read(&inner.connection), Connection::Connecting));

    *write(&inner.connection) = Connection::Connected {
        instance: "VRChat-Client-T".into(),
        client: OscQueryClient::new((Ipv4Addr::LOCALHOST, 1).into()),
    };
    inner.update_status(|st| {
        st.vrchat_instance = Some("VRChat-Client-T".into());
        true
    });
    inner.disconnect("test");
    assert!(matches!(*read(&inner.connection), Connection::Idle));
    assert!(!svc.status().connected());
}

#[test]
fn avatar_change_applies_auto_sync_and_fixed() {
    let (rt, svc, _dir) = service();
    let sink = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    sink.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    svc.inner.sender.set_target(sink.local_addr().unwrap());

    svc.inner
        .store
        .update_settings(|s| {
            s.auto_sync_parameters = vec!["Hue".into()];
            s.fixed_parameters = vec![FixedParam::new("Glasses", ParamValue::Bool(true))];
            Ok(())
        })
        .unwrap();

    let inner = svc.inner.clone();
    rt.block_on(async move {
        inner.on_avatar_change("avtr_a".into(), false);
        inner.handle_osc(IncomingMessage {
            addr: "/avatar/parameters/Hue".into(),
            args: vec![rosc::OscType::Float(0.75)],
        });
        inner.on_avatar_change("avtr_b".into(), false);
    });

    let mut received = Vec::new();
    let mut buf = [0u8; 1024];
    // avtr_a: fixed; avtr_b: auto-sync Hue + fixed.
    for _ in 0..3 {
        let (n, _) = sink.recv_from(&mut buf).unwrap();
        match rosc::decoder::decode_udp(&buf[..n]).unwrap().1 {
            rosc::OscPacket::Message(m) => received.push(m.addr),
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(
        received,
        [
            "/avatar/parameters/Glasses",
            "/avatar/parameters/Hue",
            "/avatar/parameters/Glasses"
        ]
    );
    let st = svc.status();
    assert_eq!(st.current_avatar.unwrap().id, "avtr_b");
    assert_eq!(st.previous_avatar.unwrap().id, "avtr_a");
    svc.shutdown();
}

/// VRChat announces itself via mDNS before its OSCQuery HTTP server answers.
/// The service must keep trying instead of giving up after the first failure.
#[test]
fn connects_when_vrchat_oscquery_comes_up_late() {
    let (_rt, svc, _dir) = service();

    // Reserve a port, then free it so the first connection attempts are refused.
    let addr = {
        let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        l.local_addr().unwrap()
    };
    announce(&svc, addr);
    // Wait until the first attempt has completely failed (Windows retransmits a
    // refused SYN for a while), so only the retry path can make this test pass.
    wait_until("the first attempt failed", || {
        !matches!(*read(&svc.inner.connection), Connection::Connecting)
    });
    assert!(!svc.status().connected(), "nothing is listening yet");

    let _vrchat = FakeVrchat::start_at(addr, "avtr_late", "Late", &[]);
    wait_until("the service connected to the late server", || {
        let st = svc.status();
        st.connected() && st.current_avatar.is_some_and(|a| a.id == "avtr_late")
    });
    svc.shutdown();
}
