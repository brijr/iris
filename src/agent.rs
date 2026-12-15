//! Project-local MCP registration and a real end-to-end stdio check.
//! Never run a command taken from a project's configuration.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::{Args, ValueEnum};
use rmcp::{ServiceExt, model::CallToolRequestParams};
use serde_json::{Value, json};
use tokio::{process::Command, time::timeout};

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Agent {
    Codex,
    Claude,
    Cursor,
}

impl Agent {
    fn path(self) -> &'static str {
        match self {
            Self::Codex => ".codex/config.toml",
            Self::Claude => ".mcp.json",
            Self::Cursor => ".cursor/mcp.json",
        }
    }
}

#[derive(Debug, Args)]
pub struct Init {
    /// Client to configure in this project
    #[arg(value_enum, default_value = "codex")]
    agent: Agent,
    /// Existing project root
    #[arg(long, default_value = ".")]
    dir: PathBuf,
    /// Also install optional project instructions for verifying UI edits
    #[arg(long)]
    instructions: bool,
    /// Print only the proposed Iris entry without writing anything
    #[arg(long)]
    dry_run: bool,
    /// Emit a machine-readable result
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
pub struct Doctor {
    /// Also require this client's project config to contain the Iris entry
    #[arg(long, value_enum)]
    agent: Option<Agent>,
    /// Project root to inspect with --agent
    #[arg(long, default_value = ".")]
    dir: PathBuf,
    /// Chrome-family executable to test
    #[arg(long, env = "CHROME")]
    chrome: Option<PathBuf>,
    /// Emit a machine-readable report
    #[arg(long)]
    json: bool,
}

const TOML_ENTRY: &str = "[mcp_servers.iris]\ncommand = \"iris\"\nargs = [\"mcp\"]\n";
const CONFLICT: &str = "an incompatible Iris entry exists; review it manually";

fn json_entry() -> Value {
    json!({"command": "iris", "args": ["mcp"]})
}

/// None means the client is already configured. Never print an existing
/// file or a parser's source snippet: other entries may contain credentials.
fn edited(agent: Agent, input: Option<&str>) -> Result<Option<String>> {
    if matches!(agent, Agent::Codex) {
        let text = input.unwrap_or_default();
        let doc = text
            .parse::<toml_edit::DocumentMut>()
            .map_err(|_| anyhow::anyhow!("invalid TOML"))?;
        if let Some(servers) = doc.get("mcp_servers") {
            let servers = servers
                .as_table_like()
                .context("expected an mcp_servers table")?;
            if let Some(entry) = servers.get("iris") {
                let table = entry.as_table_like().context(CONFLICT)?;
                ensure!(
                    table.get("command").and_then(|v| v.as_str()) == Some("iris")
                        && table
                            .get("args")
                            .and_then(|v| v.as_array())
                            .is_some_and(|a| a.len() == 1
                                && a.get(0).and_then(|v| v.as_str()) == Some("mcp"))
                        && table
                            .get("enabled")
                            .is_none_or(|v| v.as_bool() == Some(true))
                        && !table.contains_key("url"),
                    CONFLICT
                );
                return Ok(None);
            }
        }
        let next = if text.is_empty() {
            TOML_ENTRY.to_owned()
        } else {
            format!("{text}\n{TOML_ENTRY}")
        };
        next.parse::<toml_edit::DocumentMut>()
            .map_err(|_| anyhow::anyhow!("cannot append a server to this TOML layout"))?;
        return Ok(Some(next));
    }
    let mut doc: Value =
        serde_json::from_str(input.unwrap_or("{}")).map_err(|_| anyhow::anyhow!("invalid JSON"))?;
    let servers = doc
        .as_object_mut()
        .context("expected a JSON object")?
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("expected an mcpServers object")?;
    if let Some(entry) = servers.get("iris") {
        ensure!(
            entry["command"] == "iris"
                && entry["args"] == json!(["mcp"])
                && entry.get("url").is_none()
                && entry.get("type").is_none_or(|v| v == "stdio")
                && entry.get("disabled").is_none_or(|v| v == false),
            CONFLICT
        );
        return Ok(None);
    }
    servers.insert("iris".into(), json_entry());
    Ok(Some(serde_json::to_string_pretty(&doc)? + "\n"))
}

fn read_config(root: &Path, agent: Agent) -> Result<(PathBuf, Option<String>)> {
    ensure!(root.is_dir(), "project directory does not exist");
    let path = root.join(agent.path());
    let parent = path.parent().unwrap();
    ensure!(
        parent == root || !parent.is_symlink(),
        "refusing a symlinked config directory"
    );
    let input = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            ensure!(meta.is_file(), "expected a regular config file");
            Some(fs::read_to_string(&path)?)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };
    Ok((path, input))
}

const GUIDE: &str = include_str!("../examples/agent-guide.md");

fn guide(args: &Init) -> Result<(PathBuf, Option<String>)> {
    let file = match args.agent {
        Agent::Codex => "AGENTS.md",
        Agent::Claude => "CLAUDE.md",
        Agent::Cursor => ".cursor/rules/iris.mdc",
    };
    let path = args.dir.join(file);
    let cursor = matches!(args.agent, Agent::Cursor);
    if cursor {
        ensure!(
            !args.dir.join(".cursor").is_symlink() && !args.dir.join(".cursor/rules").is_symlink(),
            "refusing symlinked rules directory"
        );
    }
    ensure!(!path.is_symlink(), "refusing symlinked instructions");
    let old = if path.try_exists()? {
        ensure!(path.is_file(), "expected regular instructions");
        Some(fs::read_to_string(&path)?)
    } else {
        None
    };
    if old
        .as_deref()
        .is_some_and(|text| text.contains(GUIDE.trim()))
    {
        return Ok((path, None));
    }
    ensure!(
        old.as_ref()
            .is_none_or(|text| !cursor && !text.contains("<!-- iris:check")),
        "existing Iris instructions differ, review them manually"
    );
    let mut text = old.unwrap_or_default();
    if cursor {
        text.push_str(
            "---\ndescription: Verify web UI changes with Iris\nalwaysApply: true\n---\n",
        );
    }
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(GUIDE);
    Ok((path, Some(text)))
}

fn configure(args: &Init) -> Result<Value> {
    let (path, original) = read_config(&args.dir, args.agent)?;
    let next = edited(args.agent, original.as_deref())?;
    let guide_plan = args.instructions.then(|| guide(args)).transpose()?;
    let action = match (args.dry_run, next) {
        (_, None) => "unchanged",
        (true, Some(_)) => "would add",
        (false, Some(next)) => {
            let parent = path.parent().unwrap();
            fs::create_dir_all(parent)?;
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            tmp.write_all(next.as_bytes())?;
            tmp.as_file().sync_all()?;
            if original.is_some() {
                ensure!(
                    read_config(&args.dir, args.agent)?.1 == original,
                    "config changed during setup; retry"
                );
                let permissions = fs::metadata(&path)?.permissions();
                ensure!(!permissions.readonly(), "config is read-only");
                tmp.as_file().set_permissions(permissions)?;
                tmp.persist(&path)?;
            } else {
                tmp.persist_noclobber(&path)?;
            }
            "added"
        }
    };
    let mut report =
        json!({"status":"ok", "action":action, "path":path, "server":"iris", "entry":json_entry()});
    if let Some((file, update)) = guide_plan {
        let action = match update {
            None => "unchanged",
            Some(_) if args.dry_run => "would add",
            Some(text) => {
                let parent = file.parent().unwrap();
                fs::create_dir_all(parent)?;
                let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
                tmp.write_all(text.as_bytes())?;
                tmp.as_file().sync_all()?;
                if file.try_exists()? {
                    let perms = fs::metadata(&file)?.permissions();
                    ensure!(!perms.readonly(), "instructions are read-only");
                    tmp.as_file().set_permissions(perms)?;
                    ensure!(
                        guide(args)?.1.as_ref() == Some(&text),
                        "instructions changed during setup"
                    );
                    tmp.persist(&file)?;
                } else {
                    tmp.persist_noclobber(&file)?;
                }
                "added"
            }
        };
        report["instructions"] = json!({"action":action,"path":file});
    }
    Ok(report)
}

pub fn init(args: Init) -> Result<bool> {
    let result = configure(&args)
        .with_context(|| format!("configuring {}", args.dir.join(args.agent.path()).display()));
    if args.json {
        match result {
            Ok(v) => println!("{v}"),
            Err(e) => {
                println!("{}", json!({"status":"error","error":format!("{e:#}")}));
                return Ok(false);
            }
        }
    } else {
        let report = result?;
        println!(
            "{} iris in {}",
            report["action"].as_str().unwrap(),
            args.dir.join(args.agent.path()).display()
        );
        if args.instructions {
            println!(
                "{} verification instructions in {}",
                report["instructions"]["action"].as_str().unwrap(),
                report["instructions"]["path"].as_str().unwrap()
            );
            if args.dry_run {
                println!("{GUIDE}");
            }
        }
        if args.dry_run {
            if matches!(args.agent, Agent::Codex) {
                print!("{TOML_ENTRY}");
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"mcpServers":{"iris": json_entry()}}))?
                );
            }
        } else {
            println!("Reload your client in this project. It needs iris on PATH.");
        }
    }
    Ok(true)
}

async fn smoke(chrome: &Path) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let fixture = dir.path().join("iris.html");
    fs::write(
        &fixture,
        "<!doctype html><body style='margin:0'><div style='width:32px;height:24px;background:lime'></div>",
    )?;
    let url = url::Url::from_file_path(fixture.canonicalize()?)
        .map_err(|_| anyhow::anyhow!("invalid fixture path"))?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(["mcp", "--chrome"])
        .arg(chrome)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let transport = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let result = timeout(Duration::from_secs(35), async move {
        let mut client = ().serve(transport).await.context("initializing Iris MCP")?;
        let tools = client.list_all_tools().await?;
        ensure!(
            tools.iter().any(|t| t.name == "capture"),
            "capture tool missing"
        );
        let args = json!({
            "url": url.as_str(),
            "selector": "div",
            "size": "320x240",
            "scale": 1,
            "timeout_seconds": 8,
        });
        let request =
            CallToolRequestParams::new("capture").with_arguments(args.as_object().unwrap().clone());
        let response = client.call_tool(request).await?;
        ensure!(
            tools.iter().any(|t| t.name == "check"),
            "check tool missing"
        );
        let args = json!({"url":url.as_str(),"size":"320x240","inside":["div"]});
        let check = client
            .call_tool(
                CallToolRequestParams::new("check")
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await?;
        ensure!(
            check.is_error != Some(true)
                && check
                    .structured_content
                    .as_ref()
                    .is_some_and(|r| r["exit"] == 0 && r["constraints"] == "pass"),
            "MCP check failed"
        );
        client.close().await?;
        ensure!(
            response.is_error != Some(true),
            "MCP capture failed: {}",
            response
                .content
                .iter()
                .find_map(|c| c.as_text())
                .map(|c| c.text.as_str())
                .unwrap_or("check Chrome")
        );
        let image = response
            .content
            .iter()
            .find_map(|c| c.as_image())
            .context("missing inline screenshot")?;
        let png = STANDARD.decode(&image.data)?;
        let pixels =
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)?.into_rgb8();
        let report = response.structured_content.context("missing MCP report")?;
        ensure!(
            pixels.dimensions() == (32, 24)
                && pixels.get_pixel(16, 12).0 == [0, 255, 0]
                && report["css_width"] == 32
                && report["css_height"] == 24,
            "unexpected screenshot or dimensions"
        );
        Ok::<(), anyhow::Error>(())
    })
    .await;
    let shutdown = timeout(Duration::from_secs(8), child.wait()).await;
    result.context("MCP check timed out")??;
    ensure!(
        shutdown.context("MCP shutdown timed out")??.success(),
        "MCP process exited abnormally"
    );
    Ok(())
}

pub async fn doctor(args: Doctor) -> Result<bool> {
    let mut checks = Vec::new();
    let mut check = |name: &str, result: Result<String>| {
        let (ok, message) = match result {
            Ok(msg) => (true, msg),
            Err(err) => (false, format!("{err:#}")),
        };
        checks.push(json!({"name":name, "ok":ok, "message":message}));
    };
    let browser = args
        .chrome
        .or_else(crate::capture::find_chrome)
        .or_else(|| chromiumoxide::detection::default_executable(Default::default()).ok())
        .and_then(|path| which::which(path).ok());
    if let Some(path) = browser {
        check("chrome", Ok(path.display().to_string()));
        check(
            "mcp",
            smoke(&path)
                .await
                .map(|_| "stdio capture returned a verified 32×24 PNG".into()),
        );
    } else {
        check(
            "chrome",
            Err(anyhow::anyhow!(
                "Chrome not found; install Chrome or pass --chrome PATH"
            )),
        );
    }
    if let Some(agent) = args.agent {
        check(
            "path",
            which::which("iris")
                .context("install iris on the client PATH")
                .and_then(|p| {
                    ensure!(
                        p.canonicalize()? == std::env::current_exe()?.canonicalize()?,
                        "PATH points to a different Iris executable at {}",
                        p.display()
                    );
                    Ok(p.display().to_string())
                }),
        );
        check(
            "project",
            (|| {
                let (path, input) = read_config(&args.dir, agent)?;
                ensure!(
                    edited(agent, input.as_deref())?.is_none(),
                    "missing Iris entry in {}; run iris init {} --dir {}",
                    path.display(),
                    agent.to_possible_value().unwrap().get_name(),
                    args.dir.display()
                );
                Ok(path.display().to_string())
            })(),
        );
    }
    let ok = checks.iter().all(|c| c["ok"] == true);
    let version = env!("CARGO_PKG_VERSION");
    if args.json {
        println!(
            "{}",
            json!({"status":if ok {"ok"} else {"error"}, "version":version,"checks":checks})
        );
    } else {
        println!("iris {version}");
        for c in checks {
            println!(
                "{} {}: {}",
                if c["ok"] == true { "✓" } else { "✗" },
                c["name"].as_str().unwrap(),
                c["message"].as_str().unwrap()
            );
        }
    }
    Ok(ok)
}
