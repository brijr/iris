use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::Value;
use url::Url;

#[test]
fn workflow_dry_run_prints_resolved_plan_without_chrome() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/workflow.yaml");
    let output = Command::new(env!("CARGO_BIN_EXE_iris"))
        .args(["--workflow", fixture.to_str().unwrap(), "--dry-run"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "dry run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["status"], "ok");
    assert_eq!(plan["url"], "https://app.example.com/");
    assert_eq!(plan["mode"], "viewport");
    assert_eq!(plan["steps"], 1);
    assert_eq!(plan["annotations"], 2);
    assert_eq!(plan["masks"], 1);
    assert_eq!(plan["color_scheme"], "system");
    assert_eq!(plan["format"], "png");
    assert!(
        plan["output"]
            .as_str()
            .unwrap()
            .ends_with("shots/conditions.png"),
        "unexpected output: {}",
        plan["output"]
    );

    // A JSON recipe with an element frame resolves the same way.
    let temp = std::env::temp_dir().join(format!("iris-workflow-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let recipe = temp.join("element.json");
    std::fs::write(
        &recipe,
        serde_json::json!({
            "url": "example.com",
            "selector": "#conditions",
            "fast": true,
            "padding": 12,
            "color_scheme": "light",
            "session": "matteros",
            "output": "shots/conditions.png",
        })
        .to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_iris"))
        .args(["--workflow", recipe.to_str().unwrap(), "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["mode"], "element");
    assert_eq!(plan["fast"], true);
    assert_eq!(plan["scale"], 1.0);
    assert_eq!(plan["selector"], "#conditions");
    assert_eq!(plan["padding"], 12);
    assert_eq!(plan["color_scheme"], "light");
    assert_eq!(plan["session"], "matteros");

    // Unknown fields fail fast with the field named.
    let bad = temp.join("bad.yaml");
    std::fs::write(&bad, "url: example.com\nfrobnicate: 1\noutput: a.png\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_iris"))
        .args(["--workflow", bad.to_str().unwrap(), "--dry-run"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("frobnicate"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Capture flags conflict with recipe files; dry runs need a recipe.
    let output = Command::new(env!("CARGO_BIN_EXE_iris"))
        .args(["--workflow", fixture.to_str().unwrap(), "--selector", "h1"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let output = Command::new(env!("CARGO_BIN_EXE_iris"))
        .args(["--dry-run"])
        .output()
        .unwrap();
    assert!(!output.status.success());

    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn json_batch_reports_success_and_failure_on_stdout() {
    let temp = std::env::temp_dir().join(format!("iris-json-batch-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();

    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/precise-capture.html")
        .canonicalize()
        .unwrap();
    let success_url = Url::from_file_path(&fixture).unwrap();
    let mut missing_url = success_url.clone();
    missing_url.set_query(Some("missing=1"));

    let output = Command::new(env!("CARGO_BIN_EXE_iris"))
        .current_dir(&temp)
        .args([
            "--selector",
            ".capture-target",
            "--padding",
            "8",
            "--scale",
            "1",
            "--timeout",
            "3",
            "--jobs",
            "2",
            "--json",
            "-o",
            "shots",
            success_url.as_str(),
            missing_url.as_str(),
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        output.stderr.is_empty(),
        "JSON capture errors must not leak to stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    let reports: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(reports.len(), 2);

    let success = reports
        .iter()
        .find(|report| report["status"] == "ok")
        .unwrap_or_else(|| panic!("no successful capture: {reports:?}"));
    let failure = reports
        .iter()
        .find(|report| report["status"] == "error")
        .unwrap();

    assert_eq!(success["mode"], "element");
    assert_eq!(success["selector"], ".capture-target");
    assert_eq!(success["padding"], 8);
    assert!(success["output"].as_str().unwrap().starts_with('/'));
    assert!(std::path::Path::new(success["output"].as_str().unwrap()).exists());

    assert_eq!(failure["mode"], "element");
    assert_eq!(failure["selector"], ".capture-target");
    assert_eq!(failure["padding"], 8);
    assert!(failure["output"].as_str().unwrap().starts_with('/'));
    assert!(
        failure["error"]
            .as_str()
            .unwrap()
            .contains("selector never appeared: .capture-target")
    );

    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn mcp_stdio_lists_both_tools_and_returns_an_inline_capture() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/precise-capture.html")
        .canonicalize()
        .unwrap();
    let url = Url::from_file_path(fixture).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_iris"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (sender, receiver) = channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            sender.send(line.unwrap()).unwrap();
        }
    });
    let mut stdin = child.stdin.take().unwrap();

    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "iris-test", "version": "0.0.0" }
            }
        }),
    );
    let initialized = receive_response(&receiver, 1, Duration::from_secs(5));
    assert_eq!(initialized["result"]["serverInfo"]["name"], "iris");

    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }),
    );
    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
    );
    let listed = receive_response(&receiver, 2, Duration::from_secs(5));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    for name in ["check", "capture"] {
        assert!(tools.iter().any(|t| t["name"] == name));
    }

    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "capture",
                "arguments": {
                    "url": url.as_str(),
                    "selector": ".capture-target",
                    "padding": 10,
                    "size": "320x240",
                    "scale": 1,
                    "timeout_seconds": 3
                }
            }
        }),
    );
    let captured = receive_response(&receiver, 3, Duration::from_secs(15));
    let result = &captured["result"];
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["status"], "ok");
    assert_eq!(result["structuredContent"]["css_width"], 141);
    assert_eq!(result["structuredContent"]["css_height"], 81);
    assert!(result["structuredContent"].get("output").is_none());
    let image = result["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|content| content["type"] == "image")
        .unwrap();
    assert_eq!(image["mimeType"], "image/png");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(image["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(png_dimensions(&bytes), (141, 81));

    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc":"2.0", "id":4, "method":"tools/call",
            "params":{"name":"capture", "arguments":{
                "url":url.as_str(), "responsive":true, "fast":true
            }}
        }),
    );
    let batch = receive_response(&receiver, 4, Duration::from_secs(20));
    let result = &batch["result"];
    assert_eq!(result["isError"], false);
    let reports = result["structuredContent"]["captures"].as_array().unwrap();
    let images: Vec<_> = result["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "image")
        .collect();
    assert_eq!((reports.len(), images.len()), (3, 3));
    for (i, (name, w, h)) in [
        ("desktop", 1440, 900),
        ("ipad", 1024, 1366),
        ("iphone", 390, 844),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(reports[i]["size"], name);
        let png = base64::engine::general_purpose::STANDARD
            .decode(images[i]["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(png_dimensions(&png), (w, h));
    }

    let demo = url::Url::from_file_path(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/pricing.html"),
    )
    .unwrap();
    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc":"2.0","id":5,"method":"tools/call",
            "params":{"name":"check","arguments":{"url":demo.as_str(),"responsive":true,"inside":["button"]}}
        }),
    );
    let checked = receive_response(&receiver, 5, Duration::from_secs(25));
    let result = &checked["result"];
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["exit"], 1);
    assert_eq!(result["structuredContent"]["views"][2]["overflow_px"], 24);
    let crops: Vec<_> = result["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "image")
        .collect();
    assert_eq!(crops.len(), 1);
    assert!(
        base64::engine::general_purpose::STANDARD
            .decode(crops[0]["data"].as_str().unwrap())
            .unwrap()
            .len()
            <= 250 * 1024
    );

    drop(stdin);
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("Iris MCP server did not exit after stdin closed");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success());
    reader.join().unwrap();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(
        stderr.is_empty(),
        "MCP diagnostics leaked to stderr: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn mcp_sigterm_closes_chrome_and_removes_its_profile() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/precise-capture.html")
        .canonicalize()
        .unwrap();
    let url = Url::from_file_path(fixture).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_iris"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let profile_marker = format!("iris-chrome-{}-0", child.id());
    let profile = std::env::temp_dir().join(&profile_marker);
    let stdout = child.stdout.take().unwrap();
    let (sender, receiver) = channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            sender.send(line.unwrap()).unwrap();
        }
    });
    let mut stdin = child.stdin.take().unwrap();

    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "iris-signal-test", "version": "0.0.0" }
            }
        }),
    );
    receive_response(&receiver, 1, Duration::from_secs(5));
    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }),
    );
    send_message(
        &mut stdin,
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "capture",
                "arguments": {
                    "url": url.as_str(),
                    "selector": ".capture-target",
                    "size": "320x240",
                    "scale": 1,
                    "timeout_seconds": 3
                }
            }
        }),
    );
    let captured = receive_response(&receiver, 2, Duration::from_secs(15));
    assert_eq!(captured["result"]["isError"], false);

    let signal = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(signal.success());

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    drop(stdin);
    let cleanup_deadline = Instant::now() + Duration::from_secs(5);
    let leftovers = loop {
        let processes = matching_processes(&profile_marker);
        if processes.is_empty() && !profile.exists() {
            break processes;
        }
        if Instant::now() >= cleanup_deadline {
            break processes;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let profile_left = profile.exists();

    // A red run still cleans up the exact test-owned Chrome tree.
    for pid in &leftovers {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    std::thread::sleep(Duration::from_millis(500));
    let _ = std::fs::remove_dir_all(&profile);
    reader.join().unwrap();

    assert!(
        !timed_out && status.success() && leftovers.is_empty() && !profile_left,
        "SIGTERM cleanup failed: timed_out={timed_out}, status={status}, Chrome PIDs={leftovers:?}, profile_exists={profile_left}"
    );
}

fn send_message(stdin: &mut impl Write, message: Value) {
    writeln!(stdin, "{}", serde_json::to_string(&message).unwrap()).unwrap();
    stdin.flush().unwrap();
}

fn receive_response(receiver: &Receiver<String>, id: u64, timeout: Duration) -> Value {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let line = receiver
            .recv_timeout(remaining)
            .unwrap_or_else(|_| panic!("timed out waiting for MCP response id {id}"));
        let message: Value = serde_json::from_str(&line)
            .unwrap_or_else(|error| panic!("MCP stdout was not JSON: {error}: {line}"));
        if message["id"] == id {
            return message;
        }
    }
}

#[cfg(unix)]
fn matching_processes(marker: &str) -> Vec<u32> {
    let output = Command::new("ps")
        .args(["ax", "-o", "pid=,command="])
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|line| line.contains(marker))
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect()
}

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    (
        u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
        u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
    )
}

#[cfg(unix)]
#[test]
fn warm_cli_isolates_captures_and_cleans_up() {
    use std::os::unix::fs::PermissionsExt;
    let temp = std::env::temp_dir().join(format!("iris-warm-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let socket = temp.join("s");
    let mut child = Command::new(env!("CARGO_BIN_EXE_iris"))
        .args(["serve", "--socket"])
        .arg(&socket)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    let mode = std::fs::metadata(&socket).map(|meta| meta.permissions().mode() & 0o777);
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/session.html");
    let url = Url::from_file_path(fixture).unwrap();
    let capture = |selector: &str| {
        Command::new(env!("CARGO_BIN_EXE_iris"))
            .current_dir(&temp)
            .arg("--socket")
            .arg(&socket)
            .args([
                "--json",
                "--fast",
                "--selector",
                selector,
                "--timeout",
                "2",
                "-o",
                "shot.png",
                url.as_str(),
            ])
            .output()
            .unwrap()
    };
    let first = capture("#always");
    let isolated = capture("#returning");
    let again = capture("#always");
    let _ = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status();
    let status = child.wait().unwrap();
    assert!(ready.contains("Iris ready"), "{ready}");
    assert!(status.success());
    assert_eq!(mode.unwrap(), 0o600);
    assert!(!socket.exists());
    for output in [first, again] {
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["scale"], 1.0);
    }
    assert_eq!(
        png_dimensions(&std::fs::read(temp.join("shot.png")).unwrap()),
        (200, 40)
    );
    assert!(!isolated.status.success());
    assert!(
        String::from_utf8_lossy(&isolated.stdout).contains("selector never appeared"),
        "{isolated:?}"
    );
    std::fs::remove_dir_all(temp).unwrap();
}
