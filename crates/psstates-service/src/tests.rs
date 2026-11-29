use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use psstates_core::model::FixedParam;
use psstates_core::{ParamValue, Store};
use psstates_vrchat::discovery::DiscoveryEvent;
use psstates_vrchat::osc::IncomingMessage;
use psstates_vrchat::oscquery::OscQueryClient;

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
    use psstates_vrchat::oscquery::{OscQueryNode, ACCESS_READ_WRITE};
    use psstates_vrchat::server::{host_info, serve_oscquery};

    let (rt, svc, _dir) = service();

    // Reserve a port, then free it so the first connection attempts are refused.
    let port = {
        let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        l.local_addr().unwrap().port()
    };
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let inner = svc.inner.clone();
    rt.block_on(async {
        inner.handle_discovery(DiscoveryEvent::Found {
            instance: "VRChat-Client-TEST".into(),
            addrs: vec![addr],
        });
    });
    // Wait until the first attempt has completely failed (Windows retransmits a
    // refused SYN for a while), so only the retry path can make this test pass.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while matches!(*read(&svc.inner.connection), Connection::Connecting) {
        assert!(
            std::time::Instant::now() < deadline,
            "first attempt never finished"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!svc.status().connected(), "nothing is listening yet");

    // VRChat's OSCQuery server finally starts, with an avatar already loaded.
    let mut tree = OscQueryNode::container("/");
    tree.insert(
        "/avatar/change",
        OscQueryNode {
            full_path: "/avatar/change".into(),
            access: Some(ACCESS_READ_WRITE),
            osc_type: Some("s".into()),
            value: Some(vec![serde_json::json!("avtr_late")]),
            ..Default::default()
        },
    );
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
        serve_oscquery(listener, host_info("VRChat-Client-TEST", 9000), tree);
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    loop {
        let st = svc.status();
        if st.connected()
            && st
                .current_avatar
                .as_ref()
                .is_some_and(|a| a.id == "avtr_late")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "did not connect in time: {st:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    svc.shutdown();
}
