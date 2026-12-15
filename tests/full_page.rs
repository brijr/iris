// Adapted from Aktan Azat's viewport regression in #11.
use std::process::Command;

fn full(file: &std::path::Path, scale: u32) -> image::RgbImage {
    let d = tempfile::tempdir().unwrap();
    let output = d.path().join("full.png");
    let result = Command::new(env!("CARGO_BIN_EXE_iris"))
        .args([
            url::Url::from_file_path(file).unwrap().as_str(),
            "--full",
            "--size",
            "320x240",
            "--scale",
            &scale.to_string(),
            "-o",
        ])
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    image::open(output).unwrap().to_rgb8()
}

#[test]
fn full_page_keeps_viewport_relative_heights() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/full-page-layout.html");
    for s in [1, 2] {
        let im = full(&file, s);
        assert_eq!(im.dimensions(), (320 * s, 1240 * s));
        assert_eq!(im.get_pixel(10, 240 * s - 1).0, [22, 78, 154]);
        assert_eq!(im.get_pixel(10, 240 * s).0, [233, 138, 34]);
        assert_eq!(im.get_pixel(10, 1240 * s - 1).0, [39, 133, 74]);
    }
}
#[test]
fn full_page_short_and_tall() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("tall.html");
    for (h, s) in [(80, 2), (8300, 1)] {
        std::fs::write(&file,format!("<!doctype html><body style='margin:0'><div style='height:{h}px;background:lime'></div>")).unwrap();
        let im = full(&file, 2);
        assert_eq!(im.dimensions(), (320 * s, 240.max(h) * s));
        assert_eq!(im.get_pixel(0, h * s - 1).0, [0, 255, 0]);
    }
}
