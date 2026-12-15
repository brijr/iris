use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn page(root: &Path, body: &str) -> String {
    let p = root.join("index.html");
    fs::write(&p,format!("<!doctype html><meta name='viewport' content='width=device-width, initial-scale=1'><body style='margin:0'>{body}")).unwrap();
    url::Url::from_file_path(p).unwrap().to_string()
}
fn check(root: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_iris"))
        .current_dir(root)
        .env("IRIS_CACHE_DIR", root.join("cache"))
        .args(["check", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{} {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["exit"], code);
    result
}

#[test]
fn demo_attributes_overflow_to_phone_only() {
    let root = tempfile::tempdir().unwrap();
    let report = check(root.path(), &["--demo", "--out", "evidence"], 1);
    let views = report["views"].as_array().unwrap();
    assert_eq!(
        views
            .iter()
            .map(|v| v["view"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["desktop", "ipad", "iphone"]
    );
    assert!(views[..2].iter().all(|v| v["constraints"] == "pass"));
    assert_eq!(views[2]["overflow_px"], 24);
    assert_eq!(
        views[2]["findings"][0]["likely_contributor"],
        "[data-testid=\"pricing-card\"]"
    );
    assert!(root.path().join("evidence/check.md").is_file());
    assert!(
        root.path()
            .join("evidence")
            .join(views[2]["context"]["file"].as_str().unwrap())
            .is_file()
    );
    assert!(!root.path().join("cache").exists());
    check(root.path(), &["--demo", "--out", "evidence"], 2);
}

#[test]
fn invisible_overflow_is_independent_of_pixel_changes() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let html = |px| {
        format!("<main style='width:calc(100% + {px}px);background:black;height:120px'></main>")
    };
    let url = page(root, &html(0));
    check(root, &[&url, "--size", "390x844", "--save", "initial"], 0);
    page(root, &html(24));
    let r = check(
        root,
        &[&url, "--size", "390x844", "--against", "initial"],
        1,
    );
    let view = &r["views"][0];
    assert_eq!(view["comparison"], "unchanged");
    assert_eq!(view["overflow_px"], 24);
    check(root, &[&url, "--size", "390x844", "--save", "initial"], 2);
    let r = check(
        root,
        &[&url, "--size", "400x844", "--against", "initial"],
        2,
    );
    assert_eq!(r["views"][0]["comparison"], "incompatible");
    assert_eq!(r["constraints"], "fail");
}

#[test]
fn regions_masking_and_budget() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let html = |color: &str| {
        format!(
            "<div style='width:20px;height:10px;background:{color}'></div><div id='secret' style='height:32px;background:lime'>fixture</div><div style='position:absolute;top:200px;left:200px;width:4px;height:5px;background:{color}'></div>"
        )
    };
    let url = page(root, &html("blue")) + "?token=never-print-this";
    let opts = |extra: &[&str], code| {
        check(
            root,
            &[
                &[url.as_str(), "--size", "320x240", "--mask", "#secret"][..],
                extra,
            ]
            .concat(),
            code,
        )
    };
    opts(&["--save", "origin"], 0);
    page(root, &html("red"));
    let r = opts(&["--against", "origin", "--out", "shots"], 0);
    assert!(!r.to_string().contains("never-print-this"));
    let diff = &r["views"][0]["diff"];
    assert_eq!(diff["changed_pixels"], 220);
    assert_eq!(diff["total_regions"], 2);
    assert!(root.join("shots/000-320x240-2-before.png").is_file());
    assert_ne!(
        image::open(root.join("shots/000-320x240.png"))
            .unwrap()
            .to_rgb8()
            .get_pixel(112, 20)
            .0,
        [0, 255, 0]
    );
    opts(&["--against", "origin", "--max-percent", "0"], 1);
    let cache = fs::read_dir(root.join("cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(cache.join("origin/0.png"), "invalid").unwrap();
    assert_eq!(
        opts(&["--against", "origin"], 2)["views"][0]["comparison"],
        "unavailable"
    );
}

#[test]
fn no_false_alarm_for_contained_scrollers_or_below_fold_content() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let url = page(
        root,
        "<div style='overflow:auto'><div style='width:800px;height:12px'></div></div><div style='overflow:hidden'><nav style='transform:translateX(110%)'>menu</nav></div><div style='height:1200px'></div><button id='cta'>Continue</button>",
    );
    let r = check(root, &[&url, "--size", "320x240", "--visible", "#cta"], 0);
    assert_eq!(r["views"][0]["overflow_px"], 0);
    let r = check(root, &[&url, "--size", "320x240", "--inside", "#cta"], 1);
    assert_eq!(r["views"][0]["findings"][0]["reason"], "outside");
}

#[test]
fn checks_require_configured_targets_and_identify_clipping() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let url = page(
        root,
        "<div style='width:20px;overflow:hidden'><button style='width:110px'>Save</button></div><p hidden>gone</p><section style='width:100px;height:50px'>Covered</section><aside style='position:fixed;inset:0;background:white'></aside>",
    );
    let r = check(
        root,
        &[
            &url,
            "--visible",
            "h3",
            "--visible",
            "p",
            "--inside",
            "button",
            "--inside",
            "section",
        ],
        1,
    );
    let f = r["views"][0]["findings"].as_array().unwrap();
    assert_eq!(
        f.iter()
            .map(|v| v["reason"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["missing", "hidden", "clipped", "center_obstructed"]
    );
}

#[test]
fn mixed_results_retain_success_and_do_not_save_partial_runs() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let url = page(
        root,
        "<button id='menu' aria-expanded='false' onclick='document.querySelector(&quot;nav&quot;).hidden=false'>Open</button><nav hidden>Menu</nav>",
    );
    let config = json!({"version":1,"pages":[
      {"name":"open","url":url,"steps":[{"open":"#menu"}],"ready":"nav:not([hidden])","checks":["no-horizontal-overflow",{"visible":"nav"}]},
      {"name":"closed","url":url,"visible":["nav"]},
      {"name":"not-ready","url":url,"ready":"#missing","timeout_seconds":3}
    ]});
    fs::write(root.join("iris.yaml"), config.to_string()).unwrap();
    let r = check(root, &["--save", "partial"], 2);
    assert_eq!(r["views"][0]["constraints"], "pass", "{r}");
    assert_eq!(r["views"][1]["constraints"], "fail");
    assert_eq!(r["views"][2]["constraints"], "unknown");
    assert_eq!(r["constraints"], "fail");
    assert!(r.get("saved").is_none());
    let cache = fs::read_dir(root.join("cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(!cache.join("partial").exists());
    let preview = r["views"][1]["context"]["file"].as_str().unwrap();
    assert!(Path::new(preview).starts_with(cache.join(".previews")));
    assert!(fs::metadata(preview).unwrap().len() <= 250 * 1024);
}

#[test]
fn malformed_settings_and_unsafe_output_fail_closed() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    for args in [
        &["--demo", "--save", "../a"][..],
        &["--demo", "--against", "missing"],
        &["--demo", "--allow-overflow", "why"],
        &["--demo", "--size", "9000x20"],
        &["--demo", "--inside", ""],
    ] {
        check(root, args, 2);
    }
    fs::write(
        root.join("iris.yaml"),
        "version: 1\npages:\n  - url: localhost\n    unknown: 1",
    )
    .unwrap();
    check(root, &[], 2);
    let url = page(root, "<main>unchanged</main>");
    check(root, &[&url, "--mask", ".absent"], 2);
    check(root, &[&url, "--inside", "["], 2);
}

#[test]
fn instructions_are_opt_in_and_preserve_existing_guidance() {
    for (client, path) in [
        ("codex", "AGENTS.md"),
        ("claude", "CLAUDE.md"),
        ("cursor", ".cursor/rules/iris.mdc"),
    ] {
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join(path);
        let setup = |opts: &[&str]| {
            let out = Command::new(env!("CARGO_BIN_EXE_iris"))
                .current_dir(d.path())
                .args(["init", client, "--json"])
                .args(opts)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}")
        };
        setup(&[]);
        setup(&["--instructions", "--dry-run"]);
        assert!(!dest.exists());
        if client != "cursor" {
            fs::write(&dest, "existing rules").unwrap()
        }
        setup(&["--instructions"]);
        setup(&["--instructions"]);
        let text = fs::read_to_string(dest).unwrap();
        assert_eq!(text.matches("<!-- iris:check v1 -->").count(), 1);
        if client != "cursor" {
            assert!(text.starts_with("existing rules"))
        }
    }
}
