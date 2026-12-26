use crate::file_state::RecentLink;
use crate::file_state::links::{extract_from_event_tools, extract_from_text, push_recent, sanitize_links};
use serde_json::json;

#[test]
fn extracts_markdown_file_links_with_percent_encoded_spaces_and_urls() {
    let text = "Updated [IFC 기반 에이전트 공유 지식 메모리.md](file:///tmp/IFC%20기반%20에이전트%20공유%20지식%20메모리.md#L10) and see https://github.com/corca-ai/overlord/pull/24.";
    let links = extract_from_text(text);
    assert_eq!(
        links,
        vec![
            link("file", "/tmp/IFC 기반 에이전트 공유 지식 메모리.md"),
            link("url", "https://github.com/corca-ai/overlord/pull/24"),
        ]
    );
}

#[test]
fn extracts_backtick_paths_and_skips_code_fences() {
    let text = "Check `src/main.rs:42` and `My Notes.md`.\n```sh\necho ignore.md\n```\nAlso README.md.";
    let links = extract_from_text(text);
    assert!(links.iter().any(|l| l.kind == "file" && l.target == "src/main.rs"));
    assert!(links.iter().any(|l| l.kind == "file" && l.target == "My Notes.md"));
    assert!(links.iter().any(|l| l.kind == "file" && l.target == "README.md"));
}

#[test]
fn extracts_tool_call_file_and_url_arguments() {
    let claude = json!({
        "type": "assistant",
        "message": {
            "role": "assistant",
            "content": [
                {"type": "tool_use", "name": "Edit", "input": {"file_path": "/repo/src/lib.rs"}},
                {"type": "tool_use", "name": "WebFetch", "input": {"url": "https://example.com/docs"}}
            ]
        }
    });
    let links = extract_from_event_tools(&claude);
    assert_eq!(
        links,
        vec![
            link("file", "/repo/src/lib.rs"),
            link("url", "https://example.com/docs"),
        ]
    );
}

fn link(kind: &str, target: &str) -> RecentLink {
    RecentLink {
        kind: kind.into(),
        target: target.into(),
        current_turn: true,
    }
}

#[test]
fn push_recent_keeps_newest_first_deduplicated_and_capped() {
    let mut list = Vec::new();
    push_recent(
        &mut list,
        [link("file", "a.md"), link("file", "b.md"), link("file", "a.md")],
        2,
    );
    assert_eq!(list, vec![link("file", "a.md"), link("file", "b.md")]);
}

#[test]
fn extracts_korean_particle_suffixed_files_claude_pr_link_and_codex_apply_patch() {
    let text = "README.md에 반영하고 src/main.rs:42에서 확인했습니다. notes.md.bak은 무시. **https://prism.g15e.com**에서 확인.";
    let links = extract_from_text(text);
    assert_eq!(
        links,
        vec![
            link("file", "README.md"),
            link("file", "src/main.rs"),
            link("url", "https://prism.g15e.com"),
        ]
    );

    let pr_event = json!({
        "type": "pr-link",
        "prUrl": "https://github.com/corca-ai/overlord/pull/24"
    });
    assert_eq!(
        extract_from_event_tools(&pr_event),
        vec![link("url", "https://github.com/corca-ai/overlord/pull/24")]
    );

    let patch_event = json!({
        "type": "response_item",
        "payload": {
            "type": "custom_tool_call",
            "name": "apply_patch",
            "input": "*** Begin Patch\n*** Update File: src/lib.rs\n*** Add File: docs/New Guide.md\n*** End Patch"
        }
    });
    assert_eq!(
        extract_from_event_tools(&patch_event),
        vec![link("file", "src/lib.rs"), link("file", "docs/New Guide.md")]
    );
}

#[test]
fn extracts_urls_before_korean_particles_and_from_codex_commentary() {
    let text = "우선 http://m5m:8787에서 재생하고 (http://m4:5187/app)에서 확인, https://example.com을 봅니다.";
    let links = extract_from_text(text);
    assert_eq!(
        links,
        vec![
            link("url", "http://m5m:8787"),
            link("url", "http://m4:5187/app"),
            link("url", "https://example.com"),
        ]
    );

    let mut log = crate::file_state::log::Log::default();
    let commentary = json!({
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": "assistant",
            "phase": "commentary",
            "content": [{"type": "output_text", "text": "우선 http://m5m:8787에서 재생할 수 있게 하겠습니다."}]
        }
    });
    log.event(commentary.to_string().as_bytes());
    assert_eq!(log.recent_links, vec![link("url", "http://m5m:8787")]);
    assert_eq!(log.latest_response, None);
}

#[test]
fn sanitize_links_validates_files_urls_dedups_and_caps_at_ten() {
    let dir = std::env::temp_dir().join(format!("overlord-links-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let spaced = dir.join("IFC 기반 메모리.md");
    std::fs::write(&spaced, "# hi").unwrap();

    let mut raw = vec![
        link("file", &spaced.to_string_lossy()),
        link("file", "IFC 기반 메모리.md"),
        link("file", "missing.md"),
        link("url", "javascript:alert(1)"),
    ];
    raw.extend((0..35).map(|i| link("url", &format!("https://example.com/{i}"))));

    let cleaned = sanitize_links(&dir.to_string_lossy(), &raw);
    assert_eq!(cleaned.len(), 32);
    assert_eq!(cleaned[0], link("file", "IFC 기반 메모리.md"));
    assert!(cleaned.iter().all(|l| l.target != "missing.md"));
    assert!(cleaned.iter().all(|l| !l.target.starts_with("javascript:")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bare_urls_keep_international_hosts_whole_and_end_before_the_sentence() {
    // The same cases drive the terminal's links (tests/links.test.ts).
    let cases: Vec<(String, Vec<String>)> =
        serde_json::from_str(include_str!("../../../tests/bare-urls.json")).expect("bare-urls.json");
    for (text, expected) in cases {
        let found: Vec<String> = extract_from_text(&text)
            .into_iter()
            .filter(|l| l.kind == "url")
            .map(|l| l.target)
            .collect();
        assert_eq!(found, expected, "{text}");
    }
}

#[test]
fn extracts_escaped_codex_exec_apply_patch_links() {
    let exec_patch = json!({
        "type": "response_item",
        "payload": {
            "type": "custom_tool_call",
            "name": "exec",
            "input": "text(await tools.apply_patch(\"*** Begin Patch\\n*** Update File: /repo/src/store.py\\n@@\\n+x\\n*** Add File: /repo/tests/test_store.py\\n*** End Patch\"))"
        }
    });
    assert_eq!(
        extract_from_event_tools(&exec_patch),
        vec![
            link("file", "/repo/src/store.py"),
            link("file", "/repo/tests/test_store.py"),
        ]
    );
}

#[test]
fn extracts_codex_user_briefing_response_and_links() {
    let mut log = crate::file_state::log::Log::default();
    let briefing = json!({
        "type": "response_item",
        "payload": {
            "type": "function_call",
            "name": "send_message_to_user_async",
            "arguments": "{\"message\":\"중간 브리핑: `src/main.rs` 수정 완료, https://example.com/pr/9 확인\"}"
        }
    });
    log.event(briefing.to_string().as_bytes());
    assert_eq!(
        log.latest_response.as_deref(),
        Some("중간 브리핑: `src/main.rs` 수정 완료, https://example.com/pr/9 확인")
    );
    assert_eq!(
        log.recent_links,
        vec![link("url", "https://example.com/pr/9"), link("file", "src/main.rs")]
    );
}

#[test]
fn extracts_codex_web_run_and_view_image_links() {
    let web_event = json!({
        "type": "response_item",
        "payload": {
            "type": "custom_tool_call",
            "name": "exec",
            "input": "text((await tools.web__run({open:[{ref_id:\"https://example.com/spec\"}]})))"
        }
    });
    assert_eq!(
        extract_from_event_tools(&web_event),
        vec![link("url", "https://example.com/spec")]
    );

    let img_event = json!({
        "type": "response_item",
        "payload": {
            "type": "custom_tool_call",
            "name": "exec",
            "input": "image(await tools.view_image({path:'/tmp/chart.png'}))"
        }
    });
    assert_eq!(
        extract_from_event_tools(&img_event),
        vec![link("file", "/tmp/chart.png")]
    );
}

#[test]
fn long_text_full_of_links_is_read_once() {
    let many = "see https://example.com/a and https://example.com/b, ".repeat(5000);
    let began = std::time::Instant::now();
    assert!(!extract_from_text(&many).is_empty());
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    let unclosed = "](".repeat(500_000) + " [x](https://a.example/)";
    let began = std::time::Instant::now();
    extract_from_text(&unclosed);
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    let mixed = extract_from_text("the http word, then http://a.example/x and https://b.example/y");
    assert_eq!(
        mixed,
        vec![link("url", "http://a.example/x"), link("url", "https://b.example/y")]
    );
}

#[test]
fn what_stands_around_an_address_is_not_of_it() {
    let urls = |text: &str| -> Vec<String> { extract_from_text(text).into_iter().map(|l| l.target).collect() };
    let (a, b) = ("https://x.example/a", "https://x.example/b");
    assert_eq!(urls(&format!("['{a}','{b}']")), [a, b]);
    assert_eq!(urls(&format!("url='{a}';b=1")), [a]);
    assert_eq!(urls(&format!("'{a}'에서 *{b}*를")), [a, b]);
    assert_eq!(urls("see https://x.example/it's*b"), ["https://x.example/it's*b"]);
}
