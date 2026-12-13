//! Pixel comparison in the original image coordinates. Never resample a
//! screenshot to make a layout change disappear.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use image::{ImageReader, Rgba, RgbaImage};
use serde::Serialize;

#[derive(Debug, clap::Args)]
pub struct Diff {
    /// Baseline PNG, JPEG or WebP
    before: PathBuf,
    /// New PNG, JPEG or WebP
    after: PathBuf,
    /// Write a PNG highlighting differences
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Ignore per-channel differences up to this value (0-255)
    #[arg(long, default_value_t = 0)]
    threshold: u8,
    /// Allow up to this percentage of changed pixels (0-100)
    #[arg(long, default_value_t = 0.)]
    max_percent: f64,
    /// Emit a JSON report, including the bounding box of changed pixels
    #[arg(long)]
    json: bool,
}

#[derive(Serialize, Debug, PartialEq)]
struct Bounds {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct Report {
    status: &'static str,
    before: (u32, u32),
    after: (u32, u32),
    changed_pixels: u64,
    total_pixels: u64,
    changed_percent: f64,
    bounds: Option<Bounds>,
    output: Option<PathBuf>,
}

pub(crate) fn check_area(w: u32, h: u32) -> Result<()> {
    ensure!(
        u64::from(w) * u64::from(h) <= 64_000_000,
        "image comparison exceeds 64 megapixels"
    );
    Ok(())
}

pub(crate) fn read(path: &Path) -> Result<RgbaImage> {
    let decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let (w, h) = image::ImageDecoder::dimensions(&decoder);
    check_area(w, h)?;
    Ok(image::DynamicImage::from_decoder(decoder)?.into_rgba8())
}

pub(crate) fn differs(a: &Rgba<u8>, b: &Rgba<u8>, threshold: u8) -> bool {
    a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > threshold)
}

fn compare(args: &Diff) -> Result<Report> {
    ensure!(
        (0.0..=100.0).contains(&args.max_percent),
        "--max-percent must be between 0 and 100"
    );
    if let Some(out) = &args.out {
        ensure!(
            out.extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("png")),
            "diff output must end in .png"
        );
        if out.exists() {
            let dest = out.canonicalize()?;
            ensure!(
                dest != args.before.canonicalize()? && dest != args.after.canonicalize()?,
                "diff output must not replace an input"
            );
        }
    }
    let before =
        read(&args.before).with_context(|| format!("reading {}", args.before.display()))?;
    let after = read(&args.after).with_context(|| format!("reading {}", args.after.display()))?;
    let w = before.width().max(after.width());
    let h = before.height().max(after.height());
    check_area(w, h)?;
    let mut output = args.out.as_ref().map(|_| RgbaImage::new(w, h));
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    let mut changed = 0u64;
    let mut total = 0u64;
    for y in 0..h {
        for x in 0..w {
            let a = before.get_pixel_checked(x, y);
            let b = after.get_pixel_checked(x, y);
            let color = match (a, b) {
                (None, None) => continue,
                (Some(_), None) => Some([42, 95, 240, 255]),
                (None, Some(_)) => Some([255, 149, 0, 255]),
                (Some(a), Some(b)) => differs(a, b, args.threshold).then_some([231, 25, 78, 255]),
            };
            total += 1;
            if color.is_some() {
                changed += 1;
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
            if let Some(canvas) = &mut output {
                let pixel = color.unwrap_or_else(|| {
                    // A faint, desaturated reference keeps changes in context.
                    let [r, g, b, alpha] = b.unwrap().0;
                    let gray = (u32::from(r) + u32::from(g) * 2 + u32::from(b)) / 4;
                    let light = 255 - ((255 - gray) * u32::from(alpha) / 1020) as u8;
                    [light, light, light, 255]
                });
                canvas.put_pixel(x, y, Rgba(pixel));
            }
        }
    }
    if let (Some(out), Some(canvas)) = (&args.out, output) {
        let dir = out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        canvas.write_to(tmp.as_file_mut(), image::ImageFormat::Png)?;
        tmp.persist(out)?;
    }
    let percent = 100.0 * changed as f64 / total as f64;
    Ok(Report {
        status: if percent > args.max_percent {
            "changed"
        } else {
            "ok"
        },
        before: before.dimensions(),
        after: after.dimensions(),
        changed_pixels: changed,
        total_pixels: total,
        changed_percent: percent,
        bounds: (changed != 0).then(|| Bounds {
            x: left,
            y: top,
            width: right - left + 1,
            height: bottom - top + 1,
        }),
        output: args.out.clone(),
    })
}

pub fn run(args: Diff) -> std::process::ExitCode {
    match compare(&args) {
        Ok(report) => {
            if args.json {
                println!("{}", serde_json::json!(report));
            } else {
                println!(
                    "{}: {} of {} pixels changed ({:.4}%)",
                    report.status,
                    report.changed_pixels,
                    report.total_pixels,
                    report.changed_percent
                );
                if let Some(bounds) = report.bounds {
                    println!(
                        "{}×{} at ({}, {})",
                        bounds.width, bounds.height, bounds.x, bounds.y
                    );
                }
                if let Some(path) = report.output {
                    println!("Diff → {}", path.display());
                }
            }
            std::process::ExitCode::from(u8::from(report.status == "changed"))
        }
        Err(error) => {
            if args.json {
                println!(
                    "{}",
                    serde_json::json!({"status":"error","error":format!("{error:#}")})
                );
            } else {
                eprintln!("{error:#}");
            }
            std::process::ExitCode::from(2)
        }
    }
}
