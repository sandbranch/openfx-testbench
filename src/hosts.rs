//! Drives the two test hosts and turns what they print into facts.
//!
//! ofxtesthost is the OpenFX project's own test host and does most of the work.
//! ofxprobe is an independent host: it gives a second opinion, moving footage
//! and the Transition context, which ofxtesthost does not have.

use crate::Result;
use crate::picture::{HEIGHT, Picture, WIDTH};
use crate::sandbox::{self, End, Job, Outcome};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Host {
    TestHost,
    Probe,
}

impl Host {
    pub fn name(self) -> &'static str {
        match self {
            Host::TestHost => "ofxtesthost",
            Host::Probe => "ofxprobe",
        }
    }
}

/// Where the programs and pictures are on the real disk.
pub struct Tools {
    pub test_kit: PathBuf,
    pub probe: PathBuf,
    pub pictures: PathBuf,
    pub runs: PathBuf,
}

/// Plug-in identifiers with their versions.
type Ids = Vec<(String, String)>;

/// Everything needed to run one plug-in bundle.
pub struct Bench<'a> {
    pub tools: &'a Tools,
    pub bundle: &'a Path,
    /// A folder name for this bundle's output, unique in the run.
    pub label: String,
    pub timeout: Duration,
    pub counter: AtomicUsize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// The test footage. ofxtesthost holds one frame of it still.
    Still,
    /// The test footage, moving, with a cut from another shot just before the
    /// first rendered frame. Only ofxprobe can do this.
    Moving,
    /// A smooth picture without any noise, made by the host.
    Clean,
}

/// Linear keyframes for one parameter: its name, then frames and values.
pub type Keys = (String, Vec<(i32, Vec<f64>)>);

#[derive(Clone, Debug)]
pub struct Request {
    pub host: Host,
    pub context: String,
    /// "Byte" or "Float".
    pub depth: &'static str,
    pub input: Input,
    pub params: Vec<(String, String)>,
    pub keys: Option<Keys>,
    pub frames: RangeInclusive<i32>,
}

/// The frame that single renders use, and the first one of a sequence. It is
/// not 0, so that moving footage has a few frames before it. In ofxtesthost the
/// clip holds only the frames that are rendered: just this one in a single
/// render, so a plug-in finds no neighboring frames there.
pub const FRAME: i32 = 3;

pub struct Rendered {
    pub outcome: Outcome,
    /// How the first try ended, if that was a crash or a hang and there was a second.
    pub first_try: Option<End>,
    /// One per frame asked for, in order. None if the file is missing or broken.
    pub pictures: Vec<Option<Picture>>,
    pub command: String,
}

impl Rendered {
    pub fn complete(&self) -> bool {
        self.pictures.iter().all(Option::is_some)
    }
}

impl Bench<'_> {
    fn bundle_name(&self) -> String {
        self.bundle
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    /// One frame of the test footage: shot a, shot b, or c, which has the cut.
    pub fn input(&self, shot: char, frame: i32) -> Result<Picture> {
        Picture::read(&self.tools.pictures.join(format!("{shot}{frame:04}.ppm")))
    }

    /// Runs a host with the bundle at /plugin/NAME. With `retry`, a crash or a
    /// hang is tried once more, to tell a steady fault from a chance one.
    fn run(
        &self,
        host: Host,
        args: Vec<String>,
        retry: bool,
    ) -> Result<(Outcome, Option<End>, PathBuf)> {
        let (dir, program) = match host {
            Host::TestHost => (&self.tools.test_kit, "/host/bin/ofxtesthost"),
            Host::Probe => (&self.tools.probe, "/host/ofxprobe"),
        };
        let mut argv = vec![program.to_string()];
        argv.extend(args);
        let mut first_try = None;
        loop {
            let n = self.counter.fetch_add(1, Ordering::Relaxed);
            let out = self.tools.runs.join(format!("{}-{n:03}", self.label));
            std::fs::create_dir_all(&out)?;
            let outcome = sandbox::run(&Job {
                read: vec![
                    (dir, "/host".into()),
                    (&self.tools.pictures, "/in".into()),
                    (self.bundle, format!("/plugin/{}", self.bundle_name())),
                ],
                out: &out,
                argv: argv.clone(),
                timeout: self.timeout,
            })?;
            if retry && first_try.is_none() && !matches!(outcome.end, End::Exit(_)) {
                first_try = Some(outcome.end);
                continue;
            }
            return Ok((outcome, first_try, out));
        }
    }

    /// The plug-in identifiers in the bundle, from ofxtesthost --list.
    pub fn list(&self) -> Result<(Outcome, Option<End>, Ids)> {
        let bundle = format!("/plugin/{}", self.bundle_name());
        let (outcome, first_try, _) = self.run(
            Host::TestHost,
            vec!["--list".into(), "--verbose".into(), bundle],
            true,
        )?;
        let ids = parse_list(&outcome.stdout);
        Ok((outcome, first_try, ids))
    }

    /// Everything ofxtesthost can say about one plug-in's properties. Printing
    /// happens before a render, but a crash in that render loses it.
    pub fn properties(&self, id: &str) -> Result<(Outcome, Properties)> {
        let args = [
            "--plugin",
            id,
            "--dump-props",
            &format!("/plugin/{}", self.bundle_name()),
        ];
        let (outcome, ..) = self.run(Host::TestHost, args.map(String::from).to_vec(), false)?;
        let props = parse_properties(&outcome.stdout);
        Ok((outcome, props))
    }

    /// What ofxprobe says about one plug-in: contexts and parameters.
    pub fn probe_listing(&self, id: &str, context: &str) -> Result<Properties> {
        let base = self.probe_args(context);
        let (listing, ..) = self.run(Host::Probe, base.clone(), false)?;
        let mut manifest = base;
        manifest.extend(["--manifest".into(), id.into()]);
        let (json, ..) = self.run(Host::Probe, manifest, false)?;
        Ok(Properties {
            effect: BTreeMap::from([(CONTEXTS.into(), probe_contexts(&listing.stdout, id))]),
            params: parse_probe_params(&json.stdout),
        })
    }

    fn probe_args(&self, context: &str) -> Vec<String> {
        let dir = format!("/plugin/{}", self.bundle_name());
        let mut args = vec!["--no-system-dirs", "--dir", &dir, "--context", context];
        // Editors do offer other frames of a clip, and some plug-ins refuse to
        // work without them.
        args.extend(["--temporal", "1", "--frame-rate", "24"]);
        args.into_iter().map(String::from).collect()
    }

    pub fn render(&self, id: &str, request: &Request) -> Result<Rendered> {
        let args = match request.host {
            Host::TestHost => test_host_args(id, request, &self.bundle_name()),
            Host::Probe => {
                let mut args = self.probe_args(&request.context);
                args.extend(probe_render_args(id, request));
                args
            }
        };
        let command = std::iter::once(request.host.name())
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        let extension = match request.host {
            Host::TestHost => "pfm",
            Host::Probe => "ppm",
        };
        let (outcome, first_try, out) = self.run(request.host, args, true)?;
        let pictures = request
            .frames
            .clone()
            .map(|f| Picture::read(&out.join(format!("f{f:04}.{extension}"))).ok())
            .collect();
        // Pictures are large and quick to make again; the logs stay.
        std::fs::remove_dir_all(&out)?;
        Ok(Rendered {
            outcome,
            first_try,
            pictures,
            command,
        })
    }
}

fn test_host_args(id: &str, r: &Request, bundle: &str) -> Vec<String> {
    let mut args: Vec<String> = ["--verbose", "--plugin", id, "--context", &r.context]
        .map(String::from)
        .to_vec();
    let mut add = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));
    for (name, value) in &r.params {
        add(&["--param", &format!("{name}={value}")]);
    }
    if let Some((name, keys)) = &r.keys {
        for (time, value) in keys {
            add(&["--param", &format!("{name}@{time}={}", join(value, ","))]);
        }
    }
    add(&["--depth", r.depth]);
    match r.input {
        Input::Clean => add(&["--ramp", "--size", &format!("{WIDTH}x{HEIGHT}")]),
        _ => add(&["--in", &format!("/in/a{FRAME:04}.ppm")]),
    }
    let (first, last) = (*r.frames.start(), *r.frames.end());
    if first == last {
        add(&[
            "--time",
            &first.to_string(),
            "--out",
            &format!("/out/f{first:04}.pfm"),
        ]);
    } else {
        add(&[
            "--frames",
            &format!("{first}-{last}"),
            "--out",
            "/out/f####.pfm",
        ]);
    }
    // PFM has no alpha. A pixel check that always passes makes the host print
    // a few whole pixels, which shows whether anything at all was written.
    for (x, y) in [(5, 5), (WIDTH / 2, HEIGHT / 2), (WIDTH - 5, HEIGHT - 5)] {
        add(&["--expect", &format!("{x},{y},0,0,0,0,1e30")]);
    }
    add(&[&format!("/plugin/{bundle}")]);
    args
}

fn probe_render_args(id: &str, r: &Request) -> Vec<String> {
    let mut args: Vec<String> = [
        "--render",
        id,
        "--depth",
        &r.depth.to_lowercase(),
        "--identity",
    ]
    .map(String::from)
    .to_vec();
    let mut add = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));
    let transition = r.context == "transition";
    let (first, last) = (*r.frames.start(), *r.frames.end());
    for (name, value) in &r.params {
        add(&["--set", &format!("{name}={value}")]);
    }
    if let Some((name, keys)) = &r.keys {
        let keys: Vec<_> = keys
            .iter()
            .map(|(t, v)| format!("{t}:{}", join(v, "/")))
            .collect();
        add(&["--key", &format!("{name}={}", keys.join(","))]);
    }
    let size = format!("{WIDTH}x{HEIGHT}");
    match (r.input, r.context.as_str()) {
        (_, "generator") | (Input::Clean, _) => add(&["--size", &size]),
        (_, "transition") => add(&["--seq-from", "/in/a%04d.ppm", "--seq-to", "/in/b%04d.ppm"]),
        (Input::Still, _) => add(&[
            "--in",
            &format!("/in/a{FRAME:04}.ppm"),
            "--range",
            &format!("{first}:{last}"),
        ]),
        (Input::Moving, _) => add(&["--seq", "/in/c%04d.ppm"]),
    }
    if first == last {
        add(&[
            "--time",
            &first.to_string(),
            "--out-only",
            &format!("/out/f{first:04}.ppm"),
        ]);
        if transition && !r.params.iter().any(|(name, _)| name == "Transition") {
            add(&["--transition", "0.5"]);
        }
    } else {
        add(&["--batch", &format!("/in/batch-{first}-{last}.txt")]);
        if transition {
            add(&["--transition-ramp", &format!("{first}:{last}")]);
        }
    }
    args
}

/// The file ofxprobe reads to render several frames in one instance.
pub fn probe_batch(frames: RangeInclusive<i32>) -> String {
    frames
        .map(|f| format!("--time {f} --out-only /out/f{f:04}.ppm\n"))
        .collect()
}

pub const CONTEXTS: &str = "OfxImageEffectPropSupportedContexts";
pub const DEPTHS: &str = "OfxImageEffectPropSupportedPixelDepths";

#[derive(Clone, Debug, Default)]
pub struct Properties {
    /// Property name to values, with the quotes removed.
    pub effect: BTreeMap<String, Vec<String>>,
    pub params: Vec<Param>,
}

impl Properties {
    /// The end of each name in a list, such as "Filter" or "Float".
    pub fn short(&self, property: &str, prefix: &str) -> Vec<String> {
        let values = self.effect.get(property).into_iter().flatten();
        values
            .map(|v| v.trim_start_matches(prefix).to_string())
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Param {
    pub name: String,
    /// Such as "Double" or "Choice".
    pub kind: String,
    pub usable: bool,
    pub animates: bool,
    pub default: Vec<f64>,
    pub min: Vec<f64>,
    pub max: Vec<f64>,
    pub choices: usize,
}

impl Param {
    /// A value clearly different from the default, one number per component.
    pub fn other_value(&self) -> Option<Vec<f64>> {
        let first = self.default.first().copied().unwrap_or(0.0);
        let value = match self.kind.as_str() {
            "Boolean" => vec![f64::from(first == 0.0)],
            "Choice" if self.choices > 1 => vec![((first as usize + 1) % self.choices) as f64],
            // Colors often have no limits that mean anything.
            "RGB" => vec![1.0, 0.25, 0.0],
            "RGBA" => vec![1.0, 0.25, 0.0, 1.0],
            _ if self.is_number() => {
                let limits = self.min.iter().zip(&self.max);
                let other = |(&default, (&lo, &hi)): (&f64, (&f64, &f64))| {
                    if lo >= hi || hi - lo >= 1e6 {
                        default * 2.0 + 1.0
                    } else if hi - default >= default - lo {
                        hi
                    } else {
                        lo
                    }
                };
                self.default.iter().zip(limits).map(other).collect()
            }
            _ => return None,
        };
        (!value.is_empty() && value != self.default).then_some(value)
    }

    /// Whether it holds numbers that a host can interpolate.
    pub fn is_number(&self) -> bool {
        ["Double", "Integer", "RGB"]
            .iter()
            .any(|k| self.kind.starts_with(k))
    }
}

/// Numbers as the hosts want them on the command line.
pub fn join(values: &[f64], separator: &str) -> String {
    values
        .iter()
        .map(f64::to_string)
        .collect::<Vec<_>>()
        .join(separator)
}

fn parse_list(stdout: &str) -> Ids {
    let line = |l: &str| {
        let (id, rest) = l.split_once(" v")?;
        let (version, _) = rest.split_once("  (/plugin/")?;
        Some((id.to_string(), version.to_string()))
    };
    stdout.lines().filter_map(line).collect()
}

fn numbers(values: &[String]) -> Vec<f64> {
    values.iter().filter_map(|v| v.parse().ok()).collect()
}

/// Reads the output of ofxtesthost --dump-props.
fn parse_properties(stdout: &str) -> Properties {
    let mut effect = BTreeMap::new();
    let mut params: Vec<(String, BTreeMap<String, Vec<String>>)> = Vec::new();
    let mut section = "";
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("    ") {
            let Some((key, value)) = rest.split_once(" = ") else {
                continue;
            };
            let values = if let Some(text) = value.strip_prefix('"') {
                text.trim_end_matches('"')
                    .split("\", \"")
                    .map(String::from)
                    .collect()
            } else {
                value.split(", ").map(String::from).collect()
            };
            match (section, params.last_mut()) {
                ("effect", _) => effect.insert(key.to_string(), values),
                ("param", Some((_, props))) => props.insert(key.to_string(), values),
                _ => None,
            };
        } else if let Some(name) = line.strip_prefix("  param ") {
            section = "param";
            params.push((name.trim_end_matches(':').to_string(), BTreeMap::new()));
        } else if line.starts_with("  descriptor ") {
            section = "effect";
        } else if line.starts_with("  clip ") {
            section = "clip";
        }
        // Any other line is the rest of a text with line breaks in it.
    }
    let params = params.into_iter().map(|(name, p)| {
        let get = |key: &str| p.get(key).cloned().unwrap_or_default();
        let flag = |key: &str, unset: bool| p.get(key).map_or(unset, |v| v != &["0"]);
        // The plug-in's preferred range where it has one, else its hard limits.
        let range = |shown: &str, hard: &str| {
            let v = numbers(&get(shown));
            if v.first().is_some_and(|v| v.abs() < 1e6) {
                v
            } else {
                numbers(&get(hard))
            }
        };
        let kind = get("OfxParamPropType").first().cloned().unwrap_or_default();
        Param {
            name,
            kind: kind.trim_start_matches("OfxParamType").into(),
            usable: !flag("OfxParamPropSecret", false) && flag("OfxParamPropEnabled", true),
            animates: flag("OfxParamPropAnimates", true),
            default: numbers(&get("OfxParamPropDefault")),
            min: range("OfxParamPropDisplayMin", "OfxParamPropMin"),
            max: range("OfxParamPropDisplayMax", "OfxParamPropMax"),
            choices: get("OfxParamPropChoiceOption").len(),
        }
    });
    Properties {
        effect,
        params: params.collect(),
    }
}

/// Reads the parameter list out of ofxprobe --manifest.
fn parse_probe_params(stdout: &str) -> Vec<Param> {
    let json = stdout.find(['{', '[']).map_or("", |start| &stdout[start..]);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let effect = value.get(0).unwrap_or(&value);
    let params = effect["params"].as_array().cloned().unwrap_or_default();
    let read = |p: &serde_json::Value| {
        let list = |key: &str| -> Vec<f64> {
            p[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_f64())
                .collect()
        };
        let kind = p["type"]
            .as_str()
            .unwrap_or("")
            .trim_start_matches("OfxParamType");
        let default = match p["boolDefault"].as_bool() {
            Some(on) if kind == "Boolean" => vec![f64::from(on)],
            _ => list("defaults"),
        };
        Param {
            name: p["name"].as_str().unwrap_or("").into(),
            kind: kind.into(),
            usable: p["secret"] != true,
            animates: true, // ofxprobe does not say
            default,
            min: list("displayMin"),
            max: list("displayMax"),
            choices: p["choices"].as_array().map_or(0, Vec::len),
        }
    };
    params.iter().map(read).collect()
}

/// The contexts line for one plug-in in ofxprobe's listing.
fn probe_contexts(stdout: &str, id: &str) -> Vec<String> {
    let mut lines = stdout.lines().skip_while(|l| *l != id);
    let contexts = lines.find_map(|l| l.trim().strip_prefix("contexts "));
    let names = contexts.unwrap_or("").trim_start_matches([' ', ':']);
    names.split_whitespace().map(String::from).collect()
}

/// The status a plug-in gave for one action, from ofxtesthost --verbose.
pub fn action_status(stderr: &str, action: &str) -> Option<String> {
    let line = |l: &str| {
        let (name, status) = l.strip_prefix("  . ")?.split_once(" -> ")?;
        (name == action).then(|| status.trim().to_string())
    };
    stderr.lines().rev().find_map(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_property_dump() {
        let dump = r#"== org.example v1.0
  descriptor in context OfxImageEffectContextFilter:
    OfxImageEffectPropSupportedPixelDepths = "OfxBitDepthByte", "OfxBitDepthFloat"
  clip Source:
    OfxImageEffectPropSupportedPixelDepths = "wrong place"
  param amount:
    OfxParamPropDefault = 0.75
    OfxParamPropDisplayMax = 1
    OfxParamPropDisplayMin = 0
    OfxParamPropEnabled = 1
    OfxParamPropHint = "Two lines, "quoted"
of text"
    OfxParamPropSecret = 0
    OfxParamPropType = "OfxParamTypeDouble"
  param look:
    OfxParamPropChoiceOption = "One, or", "Two"
    OfxParamPropDefault = 1
    OfxParamPropSecret = 1
    OfxParamPropType = "OfxParamTypeChoice"
"#;
        let props = parse_properties(dump);
        assert_eq!(props.short(DEPTHS, "OfxBitDepth"), ["Byte", "Float"]);
        assert_eq!(props.params[0].other_value().unwrap(), [0.0]);
        assert!(props.params[0].usable);
        assert_eq!(props.params[1].choices, 2);
        assert_eq!(props.params[1].other_value().unwrap(), [0.0]);
        assert!(!props.params[1].usable);
    }
}
