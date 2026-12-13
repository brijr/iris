use super::*;
use crate::mcp::{ColorSchemeRequest, StepRequest};
use rmcp::schemars;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Page to verify. Omit to read iris.yaml
    url: Option<String>,
    /// Read a versioned project file instead of a URL
    #[arg(long, conflicts_with = "url")]
    config: Option<PathBuf>,
    /// Check desktop, iPad and iPhone
    #[arg(long, conflicts_with = "size")]
    responsive: bool,
    /// Preset or WxH in CSS pixels
    #[arg(long)]
    size: Option<String>,
    /// Require this CSS selector after interactions
    #[arg(long, alias = "wait-for")]
    ready: Option<String>,
    /// Require a rendered element (may be below the fold)
    #[arg(long)]
    visible: Vec<String>,
    /// Require a rendered, unclipped target inside the viewport with a hittable center
    #[arg(long)]
    inside: Vec<String>,
    /// Cover all matches before saving or returning pixels
    #[arg(long)]
    mask: Vec<String>,
    /// Allowed root overflow in CSS pixels (default 1)
    #[arg(long)]
    tolerance: Option<u32>,
    /// Explicitly skip root overflow with a reason
    #[arg(long)]
    allow_overflow: Option<String>,
    /// Pin color scheme
    #[arg(long,value_parser=["light","dark","system"])]
    color_scheme: Option<String>,
    /// Deadline in seconds per view, including queue time
    #[arg(long)]
    timeout: Option<u64>,
    /// Save a new immutable project reference
    #[arg(long, conflicts_with = "against")]
    save: Option<String>,
    /// Compare to a saved project reference
    #[arg(long)]
    against: Option<String>,
    /// Fail on more than this percentage of changed pixels
    #[arg(long, requires = "against")]
    max_percent: Option<f64>,
    /// Ignore per-channel changes up to this value
    #[arg(long, requires = "against")]
    threshold: Option<u8>,
    /// Show the project reference cache path without opening a browser
    #[arg(long, exclusive = true)]
    cache_path: bool,
    /// Explicitly export masked images, JSON and Markdown into a new directory
    #[arg(long, short)]
    out: Option<PathBuf>,
    /// Override Chrome executable
    #[arg(long, env = "CHROME")]
    chrome: Option<PathBuf>,
    /// Emit one versioned JSON result for the whole run
    #[arg(long)]
    json: bool,
    /// Run a bundled offline example with a known overflow
    #[arg(long,conflicts_with_all=["url","config"])]
    demo: bool,
}

fn timeout_default() -> u64 {
    30
}
fn tolerance_default() -> u32 {
    1
}
fn page_name() -> String {
    "page".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub url: String,
    #[serde(default = "page_name")]
    pub name: String,
    #[serde(default)]
    pub responsive: bool,
    pub size: Option<String>,
    pub color_scheme: Option<ColorSchemeRequest>,
    #[serde(default = "timeout_default")]
    pub timeout_seconds: u64,
    #[serde(default = "tolerance_default")]
    pub tolerance: u32,
    pub allow_overflow: Option<String>,
    pub ready: Option<String>,
    #[serde(default)]
    pub visible: Vec<String>,
    #[serde(default)]
    pub inside: Vec<String>,
    #[serde(default)]
    pub mask: Vec<String>,
    #[serde(default)]
    pub steps: Vec<StepRequest>,
    #[serde(default)]
    checks: Vec<Rule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
enum Rule {
    Name(String),
    Visible { visible: String },
    Inside { inside: String },
}

#[derive(Debug, Deserialize, schemars::JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    /// Store an immutable local reference for this project
    pub save: Option<String>,
    /// Compare against an existing local reference
    pub against: Option<String>,
    pub max_percent: Option<f64>,
    pub threshold: Option<u8>,
    /// Explicitly return full current frames inline over MCP
    pub full_images: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct Request {
    #[serde(flatten)]
    pub page: Case,
    #[serde(default)]
    pub comparison: Options,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    version: u8,
    base_url: Option<String>,
    pages: Vec<Case>,
}

impl Case {
    pub fn validate(&mut self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 100
                && !self.name.contains(char::is_control),
            "invalid case name"
        );
        ensure!(
            (1..=120).contains(&self.timeout_seconds),
            "timeout must be 1–120 seconds"
        );
        for rule in self.checks.drain(..) {
            match rule {
                Rule::Name(name) => ensure!(
                    name == "no-horizontal-overflow" && self.allow_overflow.is_none(),
                    "unknown or conflicting check"
                ),
                Rule::Visible { visible } => self.visible.push(visible),
                Rule::Inside { inside } => self.inside.push(inside),
            }
        }
        ensure!(
            self.allow_overflow
                .as_ref()
                .is_none_or(|r| !r.trim().is_empty()
                    && r.len() <= 200
                    && !r.contains(char::is_control)),
            "skipping overflow requires a short reason"
        );
        ensure!(
            self.allow_overflow.is_none() || !self.inside.is_empty() || !self.visible.is_empty(),
            "enable at least one check"
        );
        ensure!(
            self.visible.len() + self.inside.len() + self.mask.len() <= 64
                && self.steps.len() <= 32,
            "too many selectors or steps"
        );
        for s in self
            .visible
            .iter()
            .chain(&self.inside)
            .chain(&self.mask)
            .chain(&self.ready)
        {
            ensure!(
                !s.trim().is_empty() && s.len() <= 512 && !s.contains(char::is_control),
                "invalid CSS selector"
            );
        }
        for step in &self.steps {
            ensure!(
                matches!(
                    step,
                    StepRequest::Open { .. }
                        | StepRequest::Hover { .. }
                        | StepRequest::WaitFor { .. }
                ),
                "checks support only open, hover and wait_for on read-only fixtures"
            );
        }
        let url = crate::capture::normalize_url(&self.url)
            .map_err(|_| anyhow::anyhow!("invalid page URL"))?;
        ensure!(
            matches!(url.scheme(), "http" | "https" | "file")
                && url.username().is_empty()
                && url.password().is_none(),
            "expected HTTP(S) or a local file without credentials"
        );
        self.url = url.to_string();
        if let Some(selector) = &self.ready {
            self.steps.push(StepRequest::WaitFor {
                wait_for: selector.clone(),
            });
        }
        Ok(())
    }
}

impl Args {
    fn load(&self, demo: &std::path::Path) -> Result<Vec<Case>> {
        if self.url.is_none() && !self.demo {
            ensure!(
                !self.responsive
                    && self.size.is_none()
                    && self.ready.is_none()
                    && self.visible.is_empty()
                    && self.inside.is_empty()
                    && self.mask.is_empty()
                    && self.color_scheme.is_none()
                    && self.timeout.is_none()
                    && self.tolerance.is_none()
                    && self.allow_overflow.is_none(),
                "set per-page options inside the project file"
            );
            let path = self
                .config
                .as_deref()
                .unwrap_or(std::path::Path::new("iris.yaml"));
            let content =
                std::fs::read_to_string(path).context("provide a URL or readable iris.yaml")?;
            ensure!(content.len() <= 1024 * 1024, "project file too large");
            let mut project: Project = serde_saphyr::from_str(&content)
                .map_err(|_| anyhow::anyhow!("invalid iris.yaml, check version, pages and keys"))?;
            ensure!(project.version == 1, "expected project version 1");
            for page in &mut project.pages {
                if page.url.starts_with('/') {
                    ensure!(
                        !page.url.starts_with("//") && !page.url.contains('\\'),
                        "invalid route"
                    );
                    let base = url::Url::parse(
                        project
                            .base_url
                            .as_deref()
                            .context("relative routes need base_url")?,
                    )
                    .context("invalid base_url")?;
                    page.url = base.join(&page.url)?.to_string();
                }
            }
            return Ok(project.pages);
        }
        if self.demo {
            ensure!(
                self.save.is_none() && self.against.is_none(),
                "use a stable copy of examples/pricing.html to compare the demo"
            );
        }
        let url = if self.demo {
            std::fs::write(demo, include_str!("../../examples/pricing.html"))?;
            url::Url::from_file_path(demo)
                .map_err(|_| anyhow::anyhow!("invalid demo path"))?
                .to_string()
        } else {
            self.url.clone().context("missing URL")?
        };
        let color_scheme = self.color_scheme.as_deref().map(|name| match name {
            "dark" => ColorSchemeRequest::Dark,
            "light" => ColorSchemeRequest::Light,
            _ => ColorSchemeRequest::System,
        });
        Ok(vec![Case {
            name: page_name(),
            url,
            size: self.size.clone(),
            responsive: self.responsive || (self.demo && self.size.is_none()),
            color_scheme,
            visible: self.visible.clone(),
            inside: self.inside.clone(),
            mask: self.mask.clone(),
            ready: self.ready.clone(),
            timeout_seconds: self.timeout.unwrap_or_else(timeout_default),
            tolerance: self.tolerance.unwrap_or_else(tolerance_default),
            allow_overflow: self.allow_overflow.clone(),
            steps: vec![],
            checks: vec![],
        }])
    }
}

pub async fn cli(args: Args) -> std::process::ExitCode {
    if args.cache_path {
        return match evidence::cache() {
            Ok(path) => {
                println!("{}", path.display());
                0.into()
            }
            Err(e) => {
                eprintln!("iris check: {e}");
                2.into()
            }
        };
    }
    let execute = async {
        let temp = tempfile::tempdir()?;
        let cases = args.load(&temp.path().join("pricing.html"))?;
        let options = Options {
            save: args.save.clone(),
            against: args.against.clone(),
            max_percent: args.max_percent,
            threshold: args.threshold,
            full_images: false,
        };
        let state = Engine::new(args.chrome.clone());
        let result = run(&state, cases, options, args.out.as_deref(), false).await;
        state.close().await;
        result
    };
    match execute.await {
        Ok(result) => {
            if args.json {
                println!("{}", result.report)
            } else {
                print!("{}", result.summary)
            }
            result.code.into()
        }
        Err(e) => {
            if args.json {
                println!(
                    "{}",
                    json!({"version":1,"execution":"error","constraints":"unknown","error":e.to_string(),"exit":2})
                )
            } else {
                eprintln!("iris check: {e}")
            }
            2.into()
        }
    }
}
