use super::*;

#[test]
fn a_list_tells_an_empty_host_from_one_that_could_not_be_asked() {
    let answer = json!({ "hosts": [
        { "host": "m4", "agents": [
            { "pane": "%7", "name": "engine", "project": "tools", "state": "working" },
            { "pane": "%8", "name": null, "project": null, "state": "idle" },
            { "pane": "%9", "name": "twin", "duplicate": true, "project": "shop", "state": "idle" },
        ] },
        { "host": "m2", "agents": [] },
        { "host": "lap", "agents": null },
    ] });
    let (table, silent) = listing(&answer);
    let expected = "\
engine@m4  tools  working
—          —      idle     (no address: %8 on m4)
twin@m4    shop   idle     (duplicate name: %9 on m4)
";
    assert_eq!((table.as_str(), silent), (expected, vec!["lap"]));
}

#[test]
fn a_timeout_is_a_number_with_a_unit_or_nothing_at_all() {
    let parse = |args: &[&str]| timeout(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
    assert_eq!(parse(&[]), Some(None));
    assert_eq!(parse(&["--timeout", "0"]), Some(Some(Duration::ZERO)));
    assert_eq!(parse(&["--timeout=90s"]), Some(Some(Duration::from_secs(90))));
    assert_eq!(parse(&["--timeout", "30m"]), Some(Some(Duration::from_secs(1800))));
    for bad in [
        &["30m"][..],
        &["--timeout"],
        &["--timeout", "30"],
        &["--timeout", "-1m"],
        &["--timeout", "분"],
    ] {
        assert_eq!(parse(bad), None, "{bad:?}");
    }
}

#[test]
fn help_names_only_an_address_that_is_certain() {
    let me = |me: Value| json!({ "host": "m4", "me": me });
    let named = me(json!({ "pane": "%7", "name": "engine", "project": "shop" }));
    let (who, address) = identity(Some(&named));
    assert_eq!(
        (who.as_str(), address.as_deref()),
        ("You are engine@m4 in project shop.\n", Some("engine@m4"))
    );
    for unsure in [
        me(json!({ "pane": "%7", "name": null })),
        me(json!({ "pane": "%7", "name": "engine", "duplicate": true })),
    ] {
        let (who, address) = identity(Some(&unsure));
        assert!(
            address.is_none() && who.contains("tmux set -p -t %7 @overlord_name NAME"),
            "{who}"
        );
    }
    assert_eq!(identity(None).1, None);
    assert!(COLLABORATION.lines().all(|line| line.len() <= 50));
}
