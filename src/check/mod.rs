//! Local verification. Rendering, rule evaluation and reference comparison
//! have independent outcomes. Both transports use this same execution path.
mod evidence;
mod input;
mod observe;
use crate::engine::Engine;
use crate::mcp::{CaptureRequest, PreparedCapture};
use anyhow::{Context, Result, ensure};
use input::Options;
pub use input::{Args, Case, Request, cli};
use observe::Finding;
pub use observe::Probe;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fmt::Write, path::Path, time::Instant};

pub struct Output {
    pub code: u8,
    pub report: Value,
    pub summary: String,
    pub images: Vec<(String, Vec<u8>)>,
}
struct Frame {
    png: Vec<u8>,
    identity: String,
    width: u32,
    height: u32,
    findings: Vec<Finding>,
    view: Value,
}

fn safe_error(error: &anyhow::Error) -> &'static str {
    let message = format!("{error:#}");
    for k in [
        "http_error",
        "unexpected_route",
        "unsafe_open_target",
        "font_unavailable",
        "layout_unstable",
        "empty_document",
        "navigation_failed",
        "state_missing",
        "missing_mask",
        "image_unavailable",
        "invalid selector",
        "invalid CSS",
        "not a valid selector",
        "deadline",
        "selector never appeared",
        "target never appeared",
        "chrome launch failed",
        "timeout",
    ] {
        if message.contains(k) {
            return k;
        }
    }
    "capture_failed"
}

async fn inspect(
    state: &Engine,
    case: &Case,
    view: &str,
    job: PreparedCapture,
    start: Instant,
) -> Result<Frame> {
    let mut probe = Probe::new(case, start);
    let _permit = state.permits.acquire().await?;
    probe.mark("queue");
    let session = state.session(None).await.context("chrome launch failed")?;
    probe.mark("launch");
    let image = session
        .inspect(job.url.as_str(), &job.opts, &mut probe)
        .await?;
    let data = probe.observation.take().context("missing_measurements")?;
    let (width, height) = (image.shot.width, image.shot.height);
    let dimensions = image::ImageReader::new(std::io::Cursor::new(&image.data))
        .with_guessed_format()?
        .into_dimensions()?;
    ensure!(dimensions == (width, height), "unexpected dimensions");
    let final_url = data.environment["url"]
        .as_str()
        .and_then(|s| url::Url::parse(s).ok())
        .context("navigation_failed")?;
    ensure!(
        (job.url.scheme() == "file" && final_url.scheme() == "file"
            || final_url.origin() == job.url.origin())
            && final_url.path().trim_end_matches('/') == job.url.path().trim_end_matches('/'),
        "unexpected_route"
    );
    let findings = data.findings(case);
    let identity = evidence::hash(serde_json::to_vec(&json!({
      "v":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
      "browser":session.browser_version(),"environment":data.environment,"viewport":job.opts.viewport,
      "name":case.name,"url":job.url.as_str(),"steps":case.steps,"mask":case.mask,"scheme":case.color_scheme,
      "preset":view
    }))?);
    let mut report = json!({
       "case":case.name,"view":view,"execution":"complete",
       "route":if job.url.scheme()=="file" {"local file"}else{job.url.path()},
       "rules":{"overflow_tolerance_px":case.tolerance,"visible":case.visible,"inside":case.inside},
       "constraints":if findings.is_empty(){"pass"}else{"fail"},
       "comparison":"no_reference","viewport":[width,height],"scale":1,
       "client_width":data.client_width,"scroll_width":data.scroll_width,"overflow_px":data.excess(),
       "scroll":[data.scroll_x,data.scroll_y],"findings":findings,"warnings":data.warnings,
       "masked":image.shot.masked,"timings_ms":probe.timings
    });
    if let Some(reason) = &case.allow_overflow {
        report["overflow_skipped"] = json!(reason)
    }
    Ok(Frame {
        png: image.data,
        identity,
        width,
        height,
        findings,
        view: report,
    })
}

fn process(
    frame: &mut Frame,
    i: usize,
    reference: Option<&evidence::Reference>,
    options: &Options,
    out: Option<&Path>,
    images: &mut Vec<(String, Vec<u8>)>,
    mcp: bool,
) -> Result<bool> {
    let mut breached = false;
    let id = format!("{i:03}-{}", frame.view["view"].as_str().unwrap());
    if let Some(dir) = out {
        let name = format!("{id}.png");
        std::fs::write(dir.join(&name), &frame.png)?;
        frame.view["image"] = json!(name);
    }
    if options.full_images {
        images.push((id.clone(), frame.png.clone()))
    }
    let needs_crop = !frame.findings.is_empty() && (!mcp || images.is_empty());
    if reference.is_none() && !needs_crop {
        return Ok(false);
    }
    let current = image::load_from_memory(&frame.png)?.into_rgba8();
    if needs_crop {
        let region = evidence::context(frame, &frame.findings[0]);
        let crop = evidence::preview(&current, region)?;
        let mut name = format!("{id}-context.png");
        if let Some(dir) = out {
            std::fs::write(dir.join(&name), &crop)?
        } else if !mcp {
            name = evidence::save_preview(&crop)?.display().to_string();
        }
        if mcp && images.is_empty() {
            images.push((name.clone(), crop))
        }
        frame.view["context"] =
            json!({"file":name,"origin":[region.x,region.y],"size":[region.width,region.height]});
    }
    if let Some(reference) = reference {
        let before = match reference.read(i, frame) {
            Ok(img) => img,
            Err(e) => {
                frame.view["comparison"] = json!(if e.to_string() == "incompatible" {
                    "incompatible"
                } else {
                    "unavailable"
                });
                frame.view["error"] =
                    json!("recapture the same case and environment with a new reference name");
                return Ok(false);
            }
        };
        let (count, regions) =
            evidence::compare(&before, &current, options.threshold.unwrap_or(0))?;
        let percent = count as f64 * 100. / (frame.width * frame.height) as f64;
        breached = options.max_percent.is_some_and(|v| percent > v);
        let mut top = vec![];
        for (n, r) in regions.iter().take(3).enumerate() {
            let mut info = serde_json::to_value(r)?;
            if let Some(dir) = out {
                for (label, img) in [("before", &before), ("after", &current)] {
                    let path = format!("{id}-{}-{label}.png", n + 1);
                    std::fs::write(dir.join(&path), evidence::preview(img, *r)?)?;
                    info[label] = json!(path)
                }
            }
            if mcp && images.is_empty() {
                images.push((
                    format!("{id} changed region"),
                    evidence::preview(&current, *r)?,
                ))
            }
            top.push(info)
        }
        frame.view["comparison"] = json!(if count == 0 { "unchanged" } else { "changed" });
        frame.view["diff"] = json!({"changed_pixels":count,"changed_percent":percent,"over_budget":breached,"total_regions":regions.len(),"regions":top});
    }
    Ok(breached)
}

pub async fn run(
    state: &Engine,
    mut cases: Vec<Case>,
    options: Options,
    out: Option<&Path>,
    mcp: bool,
) -> Result<Output> {
    let start = Instant::now();
    ensure!(
        !cases.is_empty() && cases.len() <= 24,
        "expected 1–24 cases"
    );
    ensure!(
        options.against.is_none() || options.save.is_none(),
        "save and against conflict"
    );
    ensure!(
        options.against.is_some() || (options.threshold.is_none() && options.max_percent.is_none()),
        "comparison options require against"
    );
    ensure!(
        options
            .max_percent
            .is_none_or(|v| (0.0..=100.).contains(&v)),
        "max_percent must be 0–100"
    );
    for name in options.save.iter().chain(&options.against) {
        ensure!(
            !name.is_empty()
                && name.len() <= 64
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "use 1–64 letters, digits, hyphens or underscores for reference names"
        );
    }
    if let Some(name) = &options.save {
        ensure!(
            !evidence::cache()?.join(name).try_exists()?,
            "reference exists, choose another name"
        )
    }
    let mut names = std::collections::HashSet::new();
    let mut jobs = vec![];
    let mut total = 0;
    for case in &mut cases {
        case.validate()?;
        ensure!(names.insert(case.name.clone()), "duplicate case name");
        let batch = CaptureRequest::for_check(case)
            .prepare_batch()
            .context("invalid viewport, steps or capture options")?;
        for (n, job) in batch.into_iter().enumerate() {
            let v = job.opts.viewport;
            ensure!(
                v.width <= 8192
                    && v.height <= 8192
                    && u64::from(v.width) * u64::from(v.height) <= 12_000_000,
                "viewport exceeds check budget"
            );
            total += v.width * v.height;
            ensure!(
                total <= 64_000_000,
                "project exceeds 64 megapixels, split the run"
            );
            let view = if case.responsive {
                crate::capture::RESPONSIVE[n]
            } else {
                case.size.as_deref().unwrap_or("desktop")
            };
            jobs.push((&*case, view, job));
        }
    }
    let reference = options
        .against
        .as_deref()
        .map(evidence::Reference::load)
        .transpose()?;
    ensure!(
        reference.as_ref().is_none_or(|r| r.len() == jobs.len()),
        "incompatible reference, use the original matrix"
    );
    if let Some(dir) = out {
        evidence::private_dir(dir)?
    }
    let captures =
        futures::future::join_all(jobs.into_iter().map(|(case, view, job)| async move {
            let deadline = tokio::time::Instant::from_std(start + job.opts.timeout);
            let error =
                match tokio::time::timeout_at(deadline, inspect(state, case, view, job, start))
                    .await
                {
                    Ok(Ok(frame)) => return Ok(frame),
                    Ok(Err(error)) => safe_error(&error),
                    Err(_) => "deadline",
                };
            Err(json!({
                "case":case.name,"view":view,"execution":"incomplete",
                "constraints":"unknown","comparison":"unavailable","error":error
            }))
        }))
        .await;
    let mut views = vec![];
    let mut frames = Vec::new();
    let mut images = vec![];
    let mut incomplete = false;
    let mut failed = false;
    let mut budget = false;
    for (i, capture) in captures.into_iter().enumerate() {
        match capture {
            Ok(mut frame) => {
                let t = Instant::now();
                budget |= process(
                    &mut frame,
                    i,
                    reference.as_ref(),
                    &options,
                    out,
                    &mut images,
                    mcp,
                )?;
                frame.view["timings_ms"]["evidence"] = json!(t.elapsed().as_millis());
                incomplete |= matches!(
                    frame.view["comparison"].as_str(),
                    Some("incompatible" | "unavailable")
                );
                failed |= !frame.findings.is_empty();
                views.push(frame.view.take());
                frames.push(frame);
            }
            Err(view) => {
                incomplete = true;
                views.push(view)
            }
        }
    }
    let code = if incomplete {
        2
    } else {
        u8::from(failed || budget)
    };
    let constraints = if failed {
        "fail"
    } else if views.iter().any(|v| v["constraints"] == "unknown") {
        "unknown"
    } else {
        "pass"
    };
    let mut report = json!({
        "version":1,"iris_version":env!("CARGO_PKG_VERSION"),"exit":code,
        "execution":if incomplete{"incomplete"}else{"complete"},
        "constraints":constraints,"views":views,"elapsed_ms":start.elapsed().as_millis()
    });
    if let Some(name) = &options.save
        && !incomplete
    {
        evidence::store(name, &frames)?;
        report["saved"] = json!(name);
    }
    let summary = summary(&report);
    if let Some(dir) = out {
        std::fs::write(dir.join("check.json"), serde_json::to_vec_pretty(&report)?)?;
        std::fs::write(
            dir.join("check.md"),
            format!(
                "# Iris check\n\n{}\n",
                summary
                    .lines()
                    .map(|line| format!("    {line}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        )?;
    }
    Ok(Output {
        code,
        report,
        summary,
        images,
    })
}

fn summary(report: &Value) -> String {
    let mut s = String::new();
    for v in report["views"].as_array().unwrap() {
        let get = |key: &str| v[key].as_str().unwrap_or("");
        let _ = writeln!(
            s,
            "{} · {}  {}  {}",
            get("case"),
            get("view"),
            get("constraints"),
            get("comparison")
        );
        if let Some(e) = v["error"].as_str() {
            let _ = writeln!(s, "  {e}");
        }
        for f in v["findings"].as_array().into_iter().flatten() {
            let selector = f["selector"]
                .as_str()
                .or_else(|| f["likely_contributor"].as_str())
                .unwrap_or("");
            let _ = writeln!(
                s,
                "  {}  {selector}  {}",
                f["rule"].as_str().unwrap(),
                f["reason"].as_str().unwrap()
            );
        }
        if let Some(reason) = v["overflow_skipped"].as_str() {
            let _ = writeln!(s, "  overflow skipped  {reason}");
        }
        if let Some(path) = v["context"]["file"].as_str() {
            let _ = writeln!(s, "  context  {path}");
        }
        if let Some(d) = v["diff"].as_object() {
            let _ = writeln!(
                s,
                "  {} pixels changed in {} regions{}",
                d["changed_pixels"],
                d["total_regions"],
                if d["over_budget"] == true {
                    " (over budget)"
                } else {
                    ""
                }
            );
        }
        for warning in v["warnings"].as_array().into_iter().flatten() {
            let _ = writeln!(s, "  warning  {}", warning.as_str().unwrap_or("unknown"));
        }
    }
    if let Some(name) = report["saved"].as_str() {
        let _ = writeln!(s, "Saved reference {name}");
    }
    s
}
