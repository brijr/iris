use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn iris(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_iris"));
    cmd.current_dir(root);
    cmd
}

fn report(output: Output, code: i32) -> Value {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn setup_is_project_local_preserves_other_servers_and_is_idempotent() {
    for (agent, file) in [
        ("codex", ".codex/config.toml"),
        ("cursor", ".cursor/mcp.json"),
        ("claude", ".mcp.json"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(file);
        let run = |extra: &[&str]| {
            iris(dir.path())
                .args(["init", agent, "--json"])
                .args(extra)
                .output()
                .unwrap()
        };
        assert_eq!(report(run(&["--dry-run"]), 0)["action"], "would add");
        assert!(!path.exists());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let other = if agent == "codex" {
            "# keep this comment\n[mcp_servers.other]\ncommand='other-tool'"
        } else {
            r#"{"otherKey":true,"mcpServers":{"other":{"command":"other-tool"}}}"#
        };
        fs::write(&path, other).unwrap();
        assert_eq!(report(run(&[]), 0)["action"], "added");
        let contents = fs::read_to_string(&path).unwrap();
        assert!(contents.contains("other-tool"));
        if agent == "codex" {
            assert!(contents.starts_with(other));
            assert!(contents.contains("[mcp_servers.iris]"));
        } else {
            let config: Value = serde_json::from_str(&contents).unwrap();
            assert_eq!(config["otherKey"], true);
            assert_eq!(
                config["mcpServers"]["iris"],
                json!({"command":"iris","args":["mcp"]})
            );
        }
        assert_eq!(report(run(&[]), 0)["action"], "unchanged");
        assert_eq!(contents, fs::read_to_string(&path).unwrap());
    }
}

#[test]
fn setup_never_echoes_or_replaces_broken_or_conflicting_settings() {
    for (agent, file, contents) in [
        (
            "codex",
            ".codex/config.toml",
            "[mcp_servers.iris]\ncommand='keep-private'",
        ),
        ("codex", ".codex/config.toml", "[broken\nkeep-private"),
        (
            "claude",
            ".mcp.json",
            r#"{"mcpServers":{"iris":{"url":"keep-private"}}}"#,
        ),
        (
            "cursor",
            ".cursor/mcp.json",
            r#"{"mcpServers":"keep-private"}"#,
        ),
        ("cursor", ".cursor/mcp.json", "{keep-private"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        let out = iris(dir.path())
            .args(["init", agent, "--json"])
            .output()
            .unwrap();
        assert!(!format!("{out:?}").contains("keep-private"));
        assert_eq!(report(out, 1)["status"], "error");
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
    }
}

#[cfg(unix)]
#[test]
fn setup_refuses_symlinked_config_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(other.path(), dir.path().join(".codex")).unwrap();
    report(
        iris(dir.path()).args(["init", "--json"]).output().unwrap(),
        1,
    );
    assert!(!other.path().join("config.toml").exists());
}

#[test]
fn doctor_verifies_real_stdio_and_reports_bad_paths() {
    let dir = tempfile::tempdir().unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_iris")).parent().unwrap();
    let path = std::env::join_paths(
        std::iter::once(bin.to_owned())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |extra: &[&str]| {
        iris(dir.path())
            .env("PATH", &path)
            .args(["doctor", "--agent", "codex", "--json"])
            .args(extra)
            .output()
            .unwrap()
    };
    let bad = report(run(&["--chrome", "missing-chrome-test"]), 1);
    assert_eq!(bad["checks"][0]["ok"], false);
    assert!(
        bad["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "project" && v["ok"] == false)
    );
    report(
        iris(dir.path()).args(["init", "--json"]).output().unwrap(),
        0,
    );
    let good = report(run(&[]), 0);
    assert!(
        good["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "mcp" && v["ok"] == true)
    );
}

#[test]
fn diff_detects_changes_tolerances_and_errors_without_clobbering_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let save = |name: &str, image: &image::RgbaImage| image.save(dir.path().join(name)).unwrap();
    let run = |args: &[&str], code| {
        report(
            iris(dir.path())
                .args(["diff", "a.png", "b.png", "--json"])
                .args(args)
                .output()
                .unwrap(),
            code,
        )
    };
    let mut image = image::RgbaImage::from_pixel(4, 2, image::Rgba([50, 60, 70, 255]));
    save("a.png", &image);
    assert_eq!(run(&[], 2)["status"], "error");
    save("b.png", &image);
    assert!(run(&[], 0)["bounds"].is_null());
    image[(2, 1)][0] += 4;
    save("b.png", &image);
    let result = run(&["-o", "artifacts/diff.png"], 1);
    assert_eq!(result["bounds"], json!({"x":2,"y":1,"width":1,"height":1}));
    assert_eq!(result["changed_pixels"], 1);
    assert_eq!(result["changed_percent"], 12.5);
    let diff = image::open(dir.path().join("artifacts/diff.png"))
        .unwrap()
        .into_rgba8();
    assert_eq!(diff[(2, 1)].0, [231, 25, 78, 255]);
    assert_eq!(run(&["--threshold", "4"], 0)["changed_pixels"], 0);
    assert_eq!(run(&["--max-percent", "12.5"], 0)["changed_pixels"], 1);
    run(&["--max-percent", "NaN"], 2);
    run(&["-o", "./b.png"], 2);
    assert_eq!(
        image::open(dir.path().join("b.png")).unwrap().into_rgba8(),
        image
    );
    save(
        "b.png",
        &image::RgbaImage::from_pixel(2, 4, image::Rgba([50, 60, 70, 255])),
    );
    let different = run(&["--threshold", "255"], 1);
    assert_eq!(different["total_pixels"], 12);
    assert_eq!(different["changed_pixels"], 8);
}

#[test]
fn responsive_cli_and_workflow_agree_on_names_and_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/precise-capture.html");
    let url = url::Url::from_file_path(file).unwrap();
    let output = iris(dir.path())
        .args([
            url.as_str(),
            "--responsive",
            "--fast",
            "--json",
            "-o",
            "shots/page.v1.png",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().lines().count(), 3);
    let recipe =
        json!({"url":url.as_str(),"output":"shots/page.v1.png","responsive":true,"fast":true});
    fs::write(dir.path().join("test.json"), recipe.to_string()).unwrap();
    let plan = iris(dir.path())
        .args(["--workflow", "test.json", "--dry-run"])
        .output()
        .unwrap();
    assert!(plan.status.success(), "{plan:?}");
    let lines: Vec<Value> = String::from_utf8(plan.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    for (line, (name, w, h)) in lines.iter().zip([
        ("desktop", 1440, 900),
        ("ipad", 1024, 1366),
        ("iphone", 390, 844),
    ]) {
        let file = format!("shots/page.v1-{name}.png");
        assert!(Path::new(line["output"].as_str().unwrap()).ends_with(&file));
        assert_eq!(line["viewport_width"], w);
        assert_eq!(line["viewport_height"], h);
        assert_eq!(
            image::image_dimensions(dir.path().join(file)).unwrap(),
            (w, h)
        );
    }
    let rejected = iris(dir.path())
        .args([url.as_str(), "--responsive", "--size", "iphone"])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
}
