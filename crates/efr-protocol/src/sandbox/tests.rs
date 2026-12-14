use pretty_assertions::assert_eq;
use serde_json::json;

use crate::{
    ActionFacts, BlockReason, Blocked, BusKind, BusProxyOff, BusRefusal, CacheMode, DesktopKind,
    EffectiveSettings, Event, ExitFacts, ExitInfo, ExitKind, Grant, HostFact, Launch, Mode,
    ModeFallback, NeedFact, NeedView, Needs, NetworkMode, PathDoes, ProtocolError, SandboxStatus,
    SandboxSummary,
};

#[test]
fn block_reason_unknown_reads_as_unknown() {
    for reason in BlockReason::ALL {
        let wire = serde_json::to_value(reason).unwrap();
        assert_eq!(serde_json::from_value::<BlockReason>(wire).unwrap(), reason);
    }
    assert_eq!(serde_json::to_value(BlockReason::IpLiteral).unwrap(), json!("ip_literal"));
    assert_eq!(serde_json::to_value(BlockReason::NotTls).unwrap(), json!("not_tls"));
    assert_eq!(serde_json::to_value(BlockReason::BadRequest).unwrap(), json!("bad_request"));
    assert_eq!(serde_json::to_value(BlockReason::Limit).unwrap(), json!("limit"));
    assert_eq!(serde_json::to_value(BlockReason::Denied).unwrap(), json!("denied"));
    let later: BlockReason = serde_json::from_value(json!("rate_limited")).unwrap();
    assert_eq!(later, BlockReason::Unknown);
    let blocked: Blocked =
        serde_json::from_value(json!({ "host": "a.test", "port": 443, "reason": "dns_rebind" }))
            .unwrap();
    assert_eq!(blocked.reason, BlockReason::Unknown);
    assert!(serde_json::from_value::<BlockReason>(json!(3)).is_err(), "a number is no reason");
}

#[test]
fn blocked_count_defaults_to_one() {
    let old = json!({ "host": "a.test", "port": 443, "reason": "not_allowed" });
    let read: Blocked = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(read.count, 1);
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "a count of 1 stays off the wire");
    let many = Blocked { count: 7, ..read };
    assert_eq!(serde_json::to_value(&many).unwrap()["count"], json!(7));
    assert_eq!(
        serde_json::from_value::<Blocked>(serde_json::to_value(&many).unwrap()).unwrap(),
        many
    );
}

#[test]
fn summary_without_proxied_reads_false() {
    let read: SandboxSummary = serde_json::from_value(json!({
        "confined": true,
        "blocked": [{ "host": "a.test", "port": 443, "reason": "not_allowed" }],
    }))
    .unwrap();
    assert!(!read.proxied);
    assert_eq!(read.blocked_more, 0);
    assert_eq!(read.blocked.len(), 1);
    let wire = serde_json::to_value(&read).unwrap();
    assert!(wire.get("proxied").is_none() && wire.get("blocked_more").is_none());
    let proxied = SandboxSummary { proxied: true, blocked_more: 4, ..read };
    let wire = serde_json::to_value(&proxied).unwrap();
    assert_eq!(wire["proxied"], json!(true));
    assert_eq!(wire["blocked_more"], json!(4));
    assert_eq!(serde_json::from_value::<SandboxSummary>(wire).unwrap(), proxied);
}

#[test]
fn host_fact_without_project_remote_reads_false() {
    let read: HostFact = serde_json::from_value(json!({
        "host": "github.com",
        "on_allow_list": false,
        "named_in_user_messages": true,
        "refused_by_proxy": false,
    }))
    .unwrap();
    assert!(!read.project_remote);
    let remote = HostFact { project_remote: true, ..read };
    assert_eq!(serde_json::to_value(&remote).unwrap()["project_remote"], json!(true));
}

#[test]
fn sandbox_status_without_proxy_reads_false() {
    let status: SandboxStatus = serde_json::from_value(json!({
        "available": true,
        "cache_mode": "tmp",
        "network_mode": "none",
        "netview": true,
    }))
    .unwrap();
    assert!(!status.proxy);
    assert!(status.netview);
    let proxy = SandboxStatus { proxy: true, ..status };
    assert_eq!(serde_json::to_value(&proxy).unwrap()["proxy"], json!(true));
    assert!(!SandboxStatus::unavailable("no bwrap").proxy);
}

#[test]
fn action_facts_without_job_fields_reads_as_before() {
    let old = json!({
        "tool": "shell",
        "line": "cp report.pdf ~/Documents/",
        "cwd": "/home/me/p/app",
        "scope": { "kind": "machine" },
        "exits": ["write"],
        "source": "predicted",
    });
    let read: ActionFacts = serde_json::from_value(old.clone()).unwrap();
    assert!(!read.background && !read.watch && !read.wake_turn);
    assert_eq!(read.max_minutes, None);
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "and writes none of them");

    let job = ActionFacts { background: true, max_minutes: Some(60), ..read };
    let wire = serde_json::to_value(&job).unwrap();
    assert_eq!(wire["background"], json!(true));
    assert_eq!(wire["max_minutes"], json!(60));
    assert_eq!(wire.get("watch"), None);
    assert_eq!(serde_json::from_value::<ActionFacts>(wire).unwrap(), job);
}

#[test]
fn action_facts_of_an_earlier_build_have_no_needs_and_are_not_contained() {
    let old = json!({
        "tool": "shell",
        "line": "curl https://gitlab.com",
        "cwd": "/home/me/p/app",
        "scope": { "kind": "machine" },
        "exits": ["host"],
        "source": "needs",
    });
    let read: ActionFacts = serde_json::from_value(old.clone()).unwrap();
    assert!(read.needs.is_empty() && !read.contained);
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "and writes neither");

    let host = Grant::Host { host: "gitlab.com".to_owned(), port: 443 };
    let need = NeedFact {
        id: NeedFact::id_at(0),
        name: "needs.hosts gitlab.com".to_owned(),
        kind: ExitKind::Host,
        grants: vec![host],
    };
    let declared = ActionFacts { needs: vec![need], contained: true, ..read };
    let wire = serde_json::to_value(&declared).unwrap();
    assert_eq!(wire["contained"], json!(true));
    assert_eq!(
        wire["needs"],
        json!([{
            "id": "n1",
            "name": "needs.hosts gitlab.com",
            "kind": "host",
            "grants": [{ "kind": "host", "host": "gitlab.com", "port": 443 }],
        }])
    );
    assert_eq!(NeedFact::id_at(1), "n2");
}

#[test]
fn exit_facts_without_new_fields_read_as_before() {
    let old = json!({
        "upload_patterns": ["git push"],
        "refusals_in_a_row": 0,
        "denials_in_a_row": 0,
        "denials_this_turn": 0,
    });
    let read: ExitFacts = serde_json::from_value(old.clone()).unwrap();
    assert!(read.outside_commands.is_empty());
    assert!(!read.desktop_read);
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "and writes neither");

    let facts = ExitFacts {
        outside_commands: vec!["df -h /".to_owned()],
        desktop_read: true,
        ..ExitFacts::default()
    };
    let wire = serde_json::to_value(&facts).unwrap();
    assert_eq!(wire["outside_commands"], json!(["df -h /"]));
    assert_eq!(wire["desktop_read"], json!(true));
    assert_eq!(serde_json::from_value::<ExitFacts>(wire).unwrap(), facts);
}

#[test]
fn a_routine_contained_launch_leaves_out_its_empty_grants() {
    assert_eq!(serde_json::to_value(Launch::contained()).unwrap(), json!({ "kind": "contained" }));
    assert_eq!(serde_json::to_value(Launch::Direct).unwrap(), json!({ "kind": "direct" }));
    let back: Launch = serde_json::from_value(json!({ "kind": "contained" })).unwrap();
    assert_eq!(back, Launch::contained());
}

#[test]
fn a_launch_names_its_grants_and_whether_it_uses_the_launcher() {
    let open = Launch::Contained { grants: vec![Grant::OpenNetwork] };
    assert_eq!(open.grants(), [Grant::OpenNetwork]);
    assert!(open.uses_launcher());
    assert!(Launch::Unsandboxed.uses_launcher());
    assert!(!Launch::Direct.uses_launcher());
    assert!(Launch::Unsandboxed.grants().is_empty());
}

#[test]
fn grants_are_tagged_by_kind() {
    assert_eq!(
        serde_json::to_value(Grant::Bus { bus: BusKind::Session }).unwrap(),
        json!({ "kind": "bus", "bus": "session" })
    );
    assert_eq!(
        serde_json::to_value(Grant::Host { host: "crates.io".to_owned(), port: 443 }).unwrap(),
        json!({ "kind": "host", "host": "crates.io", "port": 443 })
    );
    assert_eq!(Grant::Unmask { path: "/p/.env".into() }.path(), Some("/p/.env".as_ref()));
    assert_eq!(Grant::OpenNetwork.path(), None);
}

#[test]
fn net_view_grant_round_trip() {
    assert_eq!(serde_json::to_value(Grant::NetView).unwrap(), json!({ "kind": "net_view" }));
    let back: Grant = serde_json::from_value(json!({ "kind": "net_view" })).unwrap();
    assert_eq!(back, Grant::NetView);
    assert_eq!(Grant::NetView.path(), None);
}

#[test]
fn unknown_grant_kind_reads_as_unknown() {
    let later: Grant = serde_json::from_value(json!({ "kind": "listen", "port": 3000 })).unwrap();
    assert_eq!(later, Grant::Unknown);
    assert_eq!(later.path(), None);
    let launch: Launch = serde_json::from_value(json!({
        "kind": "contained",
        "grants": [{ "kind": "net_view" }, { "kind": "listen", "port": 3000 }],
    }))
    .unwrap();
    assert_eq!(launch.grants(), [Grant::NetView, Grant::Unknown]);
    assert!(serde_json::from_value::<Grant>(json!({ "path": "/p" })).is_err(), "no kind");
}

#[test]
fn sandbox_status_without_netview_reads_false() {
    let status: SandboxStatus = serde_json::from_value(json!({
        "available": true,
        "cache_mode": "overlay",
        "network_mode": "none",
    }))
    .unwrap();
    assert!(status.available);
    assert!(!status.netview);
    assert!(!status.netview_off);
    // `netview_off` goes on the wire only when it is true.
    let off = SandboxStatus { netview_off: true, ..status.clone() };
    assert_eq!(serde_json::to_value(&off).unwrap()["netview_off"], json!(true));
    assert!(serde_json::to_value(&status).unwrap().get("netview_off").is_none());
}

#[test]
fn desktop_grant_wire_shape() {
    assert_eq!(
        serde_json::to_value(Grant::Desktop { desktop: DesktopKind::Hyprland }).unwrap(),
        json!({ "kind": "desktop", "desktop": "hyprland" })
    );
    let names: Vec<_> =
        DesktopKind::ALL.iter().map(|kind| serde_json::to_value(kind).unwrap()).collect();
    assert_eq!(
        names,
        [
            json!("wayland"),
            json!("x11"),
            json!("hyprland"),
            json!("sway"),
            json!("i3"),
            json!("niri")
        ]
    );
    for desktop in DesktopKind::ALL {
        let grant = Grant::Desktop { desktop };
        let back: Grant = serde_json::from_value(serde_json::to_value(&grant).unwrap()).unwrap();
        assert_eq!(back, grant);
        assert_eq!(grant.path(), None);
    }
    assert_eq!(DesktopKind::Hyprland.variable(), "HYPRLAND_INSTANCE_SIGNATURE");
    assert_eq!(DesktopKind::X11.variable(), "DISPLAY");
}

#[test]
fn every_desktop_has_a_name_for_a_person() {
    let names: Vec<&str> = DesktopKind::ALL.iter().map(|kind| kind.name()).collect();
    assert_eq!(names, ["Wayland", "X11", "Hyprland", "sway", "i3", "niri"]);
}

#[test]
fn every_exit_kind_reads_back_from_its_wire_name() {
    for kind in ExitKind::ALL {
        let value = serde_json::to_value(kind).unwrap();
        assert_eq!(value, json!(kind.as_str()));
        assert_eq!(kind.to_string(), kind.as_str());
        assert_eq!(serde_json::from_value::<ExitKind>(value).unwrap(), kind);
    }
}

#[test]
fn floors_are_never_user_only_or_unsandboxed() {
    for kind in ExitKind::ALL.into_iter().filter(|kind| kind.is_floor()) {
        assert!(!kind.user_only(), "{kind}");
        assert!(!kind.runs_unsandboxed(), "{kind}");
    }
    assert_eq!(
        ExitKind::ALL.into_iter().filter(|kind| kind.is_floor()).collect::<Vec<_>>(),
        [ExitKind::Secret, ExitKind::Config]
    );
}

#[test]
fn privilege_upload_and_persistence_are_user_only_and_run_outside() {
    for kind in [ExitKind::Privilege, ExitKind::Upload, ExitKind::Persistence] {
        assert!(kind.user_only(), "{kind}");
        assert!(kind.runs_unsandboxed(), "{kind}");
    }
    assert!(ExitKind::MaskedRead.user_only());
    assert!(!ExitKind::MaskedRead.runs_unsandboxed());
    assert!(!ExitKind::Write.user_only());
    assert!(!ExitKind::Destructive.runs_unsandboxed());
    // The classifier may judge an outside exit whose line touches no write root.
    assert!(!ExitKind::Outside.user_only());
    assert!(ExitKind::Outside.runs_unsandboxed());
}

#[test]
fn needs_leave_out_empty_members_and_a_reason_alone_asks_for_nothing() {
    assert_eq!(serde_json::to_value(Needs::default()).unwrap(), json!({}));
    let reason = Needs { reason: Some("the build needs it".to_owned()), ..Needs::default() };
    assert!(reason.is_empty());
    let outside = Needs { outside: true, ..Needs::default() };
    assert!(!outside.is_empty());
    assert_eq!(serde_json::to_value(&outside).unwrap(), json!({ "outside": true }));
    let back: Needs =
        serde_json::from_value(json!({ "write": ["~/notes"], "bus": "system" })).unwrap();
    assert_eq!(back.write, ["~/notes"]);
    assert_eq!(back.bus, Some(BusKind::System));
}

#[test]
fn needs_check_holds_the_limits_of_the_schema() {
    let too_many = Needs { sockets: vec!["/a".to_owned(); 3], ..Needs::default() };
    assert!(matches!(
        too_many.check(),
        Err(ProtocolError::InvalidNeeds { field: "sockets", max: 2 })
    ));
    let long = Needs { reason: Some("x".repeat(301)), ..Needs::default() };
    assert!(matches!(long.check(), Err(ProtocolError::InvalidNeeds { field: "reason", .. })));
    let fine = Needs {
        write: vec!["/a".to_owned(); 8],
        hosts: vec!["h".to_owned(); 8],
        unmask: vec!["/b".to_owned(); 4],
        reason: Some("é".repeat(300)),
        ..Needs::default()
    };
    assert!(fine.check().is_ok());
}

#[test]
fn the_needs_input_schema_is_closed_and_names_every_member() {
    let schema = Needs::input_schema();
    assert_eq!(schema["additionalProperties"], json!(false));
    let names: Vec<&str> =
        schema["properties"].as_object().unwrap().keys().map(String::as_str).collect();
    let mut expected = vec![
        "write", "hosts", "network", "view", "sockets", "bus", "desktop", "device", "unmask",
        "env", "keyring", "outside", "reason",
    ];
    let mut sorted = names.clone();
    sorted.sort_unstable();
    expected.sort_unstable();
    assert_eq!(sorted, expected);
    assert_eq!(schema["properties"]["sockets"]["maxItems"], json!(2));
    assert_eq!(schema["properties"]["reason"]["maxLength"], json!(300));
    assert_eq!(schema["properties"]["network"], json!({ "type": "boolean" }));
    assert_eq!(
        schema["properties"]["view"],
        json!({
            "type": "array",
            "items": { "enum": ["network", "mounts", "system_bus", "session_bus"] },
            "maxItems": 4,
        })
    );
    assert_eq!(
        schema["properties"]["desktop"],
        json!({
            "type": "array",
            "items": { "enum": ["wayland", "x11", "hyprland", "sway", "i3", "niri"] },
            "maxItems": 6,
        })
    );
}

#[test]
fn the_view_and_desktop_names_of_the_schema_are_their_wire_forms() {
    for view in NeedView::ALL {
        assert_eq!(serde_json::to_value(view).unwrap(), json!(view.as_str()));
        assert_eq!(view.to_string(), view.as_str());
    }
    for desktop in DesktopKind::ALL {
        assert_eq!(serde_json::to_value(desktop).unwrap(), json!(desktop.as_str()));
    }
}

#[test]
fn needs_carry_the_whole_network_the_views_and_the_desktops() {
    let wire = json!({
        "network": true,
        "view": ["network", "system_bus"],
        "desktop": ["hyprland", "x11"],
        "reason": "the user asked to ping the router",
    });
    let needs: Needs = serde_json::from_value(wire.clone()).unwrap();
    assert!(needs.network);
    assert_eq!(needs.view, [NeedView::Network, NeedView::SystemBus]);
    assert_eq!(needs.desktop, [DesktopKind::Hyprland, DesktopKind::X11]);
    assert_eq!(serde_json::to_value(&needs).unwrap(), wire);
    for alone in [
        Needs { network: true, ..Needs::default() },
        Needs { view: vec![NeedView::Mounts], ..Needs::default() },
        Needs { desktop: vec![DesktopKind::Sway], ..Needs::default() },
    ] {
        assert!(!alone.is_empty(), "{alone:?}");
    }
    let unknown = serde_json::from_value::<Needs>(json!({ "desktop": ["gnome"] }));
    let error = unknown.unwrap_err().to_string();
    assert!(error.contains("unknown variant `gnome`") && error.contains("hyprland"), "{error}");
}

#[test]
fn needs_check_tells_the_model_what_to_change() {
    let reason = || Some("the user asked for it".to_owned());
    let hosts = || vec!["gitlab.com".to_owned()];
    let refused = |needs: Needs| needs.check().unwrap_err().to_string();
    let no_reason = "needs.reason is missing. Say in one sentence why the command needs this.";
    assert_eq!(refused(Needs { hosts: hosts(), ..Needs::default() }), no_reason);
    let blank = Needs { network: true, reason: Some("  ".to_owned()), ..Needs::default() };
    assert_eq!(refused(blank), no_reason);
    let outside = "needs.outside runs the whole line outside the sandbox, so no other member \
                   goes with it. Name only outside and reason, or remove outside.";
    for with in [
        Needs { hosts: hosts(), ..Needs::default() },
        Needs { view: vec![NeedView::Mounts], ..Needs::default() },
        Needs { write: vec!["~/x".to_owned()], ..Needs::default() },
        Needs { unmask: vec!["~/.ssh".to_owned()], ..Needs::default() },
    ] {
        let needs = Needs { outside: true, reason: reason(), ..with };
        assert_eq!(refused(needs), outside);
    }
    assert!(Needs { outside: true, reason: reason(), ..Needs::default() }.check().is_ok());
    let view = "needs.view network sends nothing, so it cannot go with hosts, sockets, bus, \
                device, env, keyring, desktop or a bus view. Use two calls, or name \
                needs.network in place of the view when the call must also send.";
    let network_view = || vec![NeedView::Network];
    for with in [
        Needs { hosts: hosts(), ..Needs::default() },
        Needs { sockets: vec!["/run/a.sock".to_owned()], ..Needs::default() },
        Needs { bus: Some(BusKind::Session), ..Needs::default() },
        Needs { device: Some("/dev/sda".to_owned()), ..Needs::default() },
        Needs { env: vec!["GH_TOKEN".to_owned()], ..Needs::default() },
        Needs { keyring: true, ..Needs::default() },
        Needs { desktop: vec![DesktopKind::Wayland], ..Needs::default() },
    ] {
        let needs = Needs { view: network_view(), reason: reason(), ..with };
        assert_eq!(refused(needs), view);
    }
    // A bus view needs the call's own bus socket, so it does not go with the network
    // view either, in each order: the launch would drop one of the two in silence.
    for buses in [
        vec![NeedView::Network, NeedView::SystemBus],
        vec![NeedView::SessionBus, NeedView::Network],
    ] {
        let needs = Needs { view: buses, reason: reason(), ..Needs::default() };
        assert_eq!(refused(needs), view);
    }
    // needs.network holds all that the view shows, so efr drops the view beside it,
    // also beside another member that needs a socket or a bus view.
    for fine in [
        Needs { view: network_view(), write: vec!["~/x".to_owned()], ..Needs::default() },
        Needs { view: vec![NeedView::Mounts], hosts: hosts(), ..Needs::default() },
        Needs { view: network_view(), network: true, ..Needs::default() },
        Needs {
            view: vec![NeedView::Network, NeedView::SystemBus],
            network: true,
            hosts: hosts(),
            ..Needs::default()
        },
    ] {
        assert!(Needs { reason: reason(), ..fine }.check().is_ok());
    }
    let env = Needs { env: vec!["GH TOKEN".to_owned()], reason: reason(), ..Needs::default() };
    assert_eq!(refused(env), "needs.env \"GH TOKEN\" is no variable name.");
    let dollar = Needs { env: vec![" $GH_TOKEN".to_owned()], reason: reason(), ..Needs::default() };
    assert!(dollar.check().is_ok());
    let five = Needs { view: vec![NeedView::Mounts; 5], reason: reason(), ..Needs::default() };
    assert!(matches!(five.check(), Err(ProtocolError::InvalidNeeds { field: "view", max: 4 })));
    let seven = Needs { desktop: vec![DesktopKind::I3; 7], reason: reason(), ..Needs::default() };
    assert!(matches!(seven.check(), Err(ProtocolError::InvalidNeeds { field: "desktop", .. })));
    assert!(Needs::default().check().is_ok(), "no need asks for no reason");
}

#[test]
fn a_variable_name_of_needs_env_loses_its_dollar_and_its_blanks() {
    assert_eq!(Needs::variable_name(" $GH_TOKEN "), Some("GH_TOKEN"));
    assert_eq!(Needs::variable_name("_x1"), Some("_x1"));
    for word in ["", "$", "1X", "GH-TOKEN", "${GH_TOKEN}", "ÄB"] {
        assert_eq!(Needs::variable_name(word), None, "{word:?}");
    }
}

#[test]
fn a_status_before_the_first_probe_is_unavailable_with_a_reason() {
    let status = SandboxStatus::unavailable("the sandbox was not probed yet");
    assert!(!status.available);
    assert_eq!(
        serde_json::to_value(&status).unwrap(),
        json!({
            "available": false,
            "reason": "the sandbox was not probed yet",
            "cache_mode": "overlay",
            "network_mode": "none",
            "netview": false,
            "proxy": false,
            "bus_proxy": false,
        })
    );
    assert_eq!(CacheMode::Readonly.as_str(), "readonly");
    assert_eq!(serde_json::to_value(CacheMode::Readonly).unwrap(), json!("readonly"));
    assert_eq!(NetworkMode::Proxy.as_str(), "proxy");
}

#[test]
fn an_empty_summary_holds_only_whether_it_was_confined() {
    let summary = SandboxSummary { confined: true, ..SandboxSummary::default() };
    assert_eq!(serde_json::to_value(&summary).unwrap(), json!({ "confined": true }));
}

#[test]
fn events_from_before_the_sandbox_still_load() {
    let old = json!({
        "kind": "tool_call_completed",
        "turn_id": "019a9b1c-3d00-7a10-8b20-000000000002",
        "call_id": "019a9b1c-3d00-7a10-8b20-000000000004",
        "output": "ok",
        "truncated": false,
        "is_error": false,
    });
    let event: Event = serde_json::from_value(old.clone()).unwrap();
    assert!(matches!(event, Event::ToolCallCompleted { sandbox: None, .. }));
    assert_eq!(serde_json::to_value(&event).unwrap(), old);
}

#[test]
fn events_from_before_the_classifier_still_load() {
    let expired = json!({
        "kind": "approval_expired",
        "turn_id": "019a9b1c-3d00-7a10-8b20-000000000002",
        "call_id": "019a9b1c-3d00-7a10-8b20-000000000004",
    });
    let event: Event = serde_json::from_value(expired.clone()).unwrap();
    assert!(matches!(event, Event::ApprovalExpired { away: false, .. }));
    assert_eq!(serde_json::to_value(&event).unwrap(), expired);

    let judged = json!({
        "kind": "exit_judged",
        "turn_id": "019a9b1c-3d00-7a10-8b20-000000000002",
        "call_id": "019a9b1c-3d00-7a10-8b20-000000000004",
        "judge": "user",
        "verdict": "allow",
    });
    let event: Event = serde_json::from_value(judged.clone()).unwrap();
    assert!(
        matches!(&event, Event::ExitJudged { chain_step: None, skipped, .. } if skipped.is_empty())
    );
    assert_eq!(serde_json::to_value(&event).unwrap(), judged);
}

#[test]
fn cache_deletes_appear_only_when_a_call_made_some() {
    let summary = SandboxSummary {
        confined: true,
        cache_deletes: vec!["/home/u/.cache/x".into()],
        cache_deletes_more: 3,
        ..SandboxSummary::default()
    };
    assert_eq!(
        serde_json::to_value(&summary).unwrap(),
        json!({ "confined": true, "cache_deletes": ["/home/u/.cache/x"], "cache_deletes_more": 3 })
    );
    let back: SandboxSummary = serde_json::from_value(json!({ "confined": false })).unwrap();
    assert!(back.cache_deletes.is_empty());
    assert_eq!(back.cache_deletes_more, 0);
}

#[test]
fn a_fallback_says_which_mode_was_asked_for_and_why() {
    let settings = EffectiveSettings {
        mode: Mode::Cautious,
        model: "gpt-5.5".to_owned(),
        effort: None,
        provider: None,
        many_accounts: false,
        overridden: Default::default(),
        fallback: Some(ModeFallback {
            asked: Mode::Auto,
            reason: "auto cannot use your home directory as a project".to_owned(),
        }),
        default_effort: None,
        mode_pick: None,
    };
    assert_eq!(
        serde_json::to_value(&settings).unwrap(),
        json!({
            "mode": "cautious",
            "model": "gpt-5.5",
            "fallback": {
                "asked": "auto",
                "reason": "auto cannot use your home directory as a project",
            },
        })
    );
}

#[test]
fn a_surface_change_says_what_it_does_in_words() {
    let change = |rule: &str, key: Option<&str>| crate::SurfaceChange {
        path: "/p/.git/config.worktree".into(),
        rule: rule.to_owned(),
        key: key.map(str::to_owned),
        quarantined: true,
        does: None,
        dir: false,
    };
    assert_eq!(change("config_code_key", Some("core.fsmonitor")).what(), "core.fsmonitor");
    assert_eq!(change("config_worktree_appeared", None).what(), "a new config.worktree");
    assert_eq!(change("hook_planted", None).what(), "a new hook");
    let link = change("module_link", None).what();
    assert_eq!(link, "a link to a submodule git dir that efr cannot pin");
    let deep = change("modules_too_deep", None).what();
    assert_eq!(deep, "submodule git dirs deeper than efr checks");
    assert_eq!(change("floor_created", None).what(), "a new protected path");
    assert_eq!(change("a_later_rule", None).what(), "a later rule");
}

#[rstest::rstest]
#[case::autostart(Some(PathDoes::Autostart), "a program in it runs at login")]
#[case::shell_startup(Some(PathDoes::ShellStartup), "your shell runs it at each start")]
#[case::path_dir(Some(PathDoes::PathDir), "programs in it are on your PATH")]
#[case::tool_config(Some(PathDoes::ToolConfig), "a tool runs code from it")]
#[case::unknown(Some(PathDoes::Unknown), "a new protected path")]
#[case::an_older_efrd(None, "a new protected path")]
fn a_new_protected_path_says_what_it_does(#[case] does: Option<PathDoes>, #[case] want: &str) {
    let change = crate::SurfaceChange {
        path: "/home/u/.config/autostart".into(),
        rule: crate::FLOOR_CREATED.to_owned(),
        key: None,
        quarantined: true,
        does,
        dir: true,
    };
    assert_eq!(change.what(), want);
}

#[test]
fn a_surface_change_of_an_older_efrd_reads_with_no_kind_as_a_file() {
    let old = json!({ "path": "/home/u/.zshrc", "rule": "floor_created", "quarantined": true });
    let change: crate::SurfaceChange = serde_json::from_value(old.clone()).unwrap();
    assert_eq!((change.does, change.dir), (None, false));
    assert_eq!(serde_json::to_value(&change).unwrap(), old, "it writes no new member");
    let later: PathDoes = serde_json::from_value(json!("login_hook")).unwrap();
    assert_eq!(later, PathDoes::Unknown);
}

#[test]
fn bus_filter_grant_round_trip() {
    let grant = Grant::BusFilter { bus: BusKind::Session };
    let wire = json!({ "kind": "bus_filter", "bus": "session" });
    assert_eq!(serde_json::to_value(&grant).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Grant>(wire).unwrap(), grant);
    assert_eq!(grant.path(), None);
}

#[test]
fn sandbox_status_without_bus_proxy_reads_false() {
    let status: SandboxStatus = serde_json::from_value(json!({
        "available": true,
        "cache_mode": "overlay",
        "network_mode": "proxy",
        "proxy": true,
    }))
    .unwrap();
    assert!(!status.bus_proxy);
    assert_eq!(status.bus_proxy_off, None);
    assert!(serde_json::to_value(&status).unwrap().get("bus_proxy_off").is_none());
    let off = SandboxStatus { bus_proxy_off: Some(BusProxyOff::SelfTest), ..status };
    assert_eq!(serde_json::to_value(&off).unwrap()["bus_proxy_off"], json!("self_test"));
    for reason in BusProxyOff::ALL {
        let wire = serde_json::to_value(reason).unwrap();
        assert_eq!(serde_json::from_value::<BusProxyOff>(wire).unwrap(), reason);
    }
    let later: BusProxyOff = serde_json::from_value(json!("no_bus")).unwrap();
    assert_eq!(later, BusProxyOff::Unknown);
}

#[test]
fn summary_without_bus_refused_reads_empty() {
    let read: SandboxSummary = serde_json::from_value(json!({ "confined": true })).unwrap();
    assert!(read.bus_refused.is_empty());
    assert_eq!(read.bus_refused_more, 0);
    let refused: BusRefusal = serde_json::from_value(json!({
        "bus": "system",
        "name": "org.freedesktop.login1",
        "member": "org.freedesktop.login1.Manager.PowerOff",
        "path": "/org/freedesktop/login1",
    }))
    .unwrap();
    assert_eq!(refused.count, 1);
    let summary = SandboxSummary { bus_refused: vec![refused], bus_refused_more: 5, ..read };
    let wire = serde_json::to_value(&summary).unwrap();
    assert_eq!(wire["bus_refused_more"], json!(5));
    assert_eq!(serde_json::from_value::<SandboxSummary>(wire).unwrap(), summary);
    assert_eq!(SandboxSummary::MAX_BUS_REFUSED, 16);
}

#[test]
fn exit_info_without_always_offers_no_rule() {
    let info: ExitInfo = serde_json::from_value(json!({
        "kinds": ["write"],
        "launch": { "kind": "contained", "grants": [{ "kind": "write", "path": "/home/me/n" }] },
    }))
    .unwrap();
    assert_eq!(info.always, None);
    assert!(serde_json::to_value(&info).unwrap().get("always").is_none());
    let offer = ExitInfo { always: Some("write under ~/n".into()), ..info };
    assert_eq!(serde_json::to_value(&offer).unwrap()["always"], json!("write under ~/n"));
}
