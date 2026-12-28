//! The checks done on each plug-in, and what their outcomes mean.

use crate::Result;
use crate::hosts::{
    Bench, CONTEXTS, DEPTHS, FRAME, Host, Input, Param, Properties, Rendered, Request,
    action_status, join,
};
use crate::picture::{HEIGHT, Picture, WIDTH};
use crate::recipe::{Fault, Finding, Recipe};
use crate::sandbox::{End, Outcome};
use serde::Serialize;

/// Ordered from best to worst, so that the worst one sums up a list.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Pass,
    /// Worth knowing, and allowed by the OpenFX specification.
    Note,
    /// The check makes no sense for this plug-in.
    NotApplicable,
    /// The check did not happen. The detail says why.
    NotRun,
    /// The plug-in, or our hosts, do not offer what the check needs.
    Unsupported,
    /// Something looks odd and the bench cannot tell whether it is a fault.
    Unresolved,
    /// It finished and the result is wrong.
    Fail,
    /// The plug-in or the host reported an error.
    Error,
    Hang,
    Crash,
}

impl Check {
    /// An open question that nobody has explained as expected.
    pub fn is_open(&self) -> bool {
        self.status == Status::Unresolved
            && self
                .finding
                .as_ref()
                .is_none_or(|f| f.fault != Fault::Expected)
    }
}

impl Status {
    pub fn is_problem(self) -> bool {
        self >= Status::Fail
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Check {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// The host's command line. Paths are those inside the sandbox.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finding: Option<Finding>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct PluginReport {
    pub bundle: String,
    pub binary_sha256: String,
    pub id: String,
    pub version: String,
    pub contexts: Vec<String>,
    pub tested_context: String,
    pub pixel_depths: Vec<String>,
    /// Whether any check saw it change a picture, or make one.
    pub effect_seen: bool,
    /// Name and type of each parameter.
    pub params: Vec<(String, String)>,
    pub checks: Vec<Check>,
}

impl PluginReport {
    pub fn check(&self, name: &str) -> Option<&Check> {
        self.checks.iter().find(|c| c.name == name)
    }

    pub fn worst(&self) -> Status {
        self.checks
            .iter()
            .map(|c| c.status)
            .max()
            .unwrap_or(Status::NotRun)
    }

    fn add(&mut self, name: &'static str, status: Status, detail: impl Into<String>) {
        self.checks.push(Check {
            name,
            status,
            detail: detail.into(),
            host: None,
            seconds: None,
            command: None,
            finding: None,
        });
    }

    fn add_run(&mut self, name: &'static str, verdict: Verdict, host: Host, run: &Rendered) {
        self.add(name, verdict.0, verdict.1);
        let check = self.checks.last_mut().expect("just added");
        check.host = Some(host.name());
        check.seconds = Some((run.outcome.seconds * 1000.0).round() / 1000.0);
        check.command = Some(run.command.clone());
    }
}

type Verdict = (Status, String);

/// Checks that need a working basic render first.
const FOLLOW_UPS: [&str; 5] = ["effect", "repeat", "parameter", "sequence", "animation"];
/// Checks with other footage: as a clip of one frame, as a clip of five, and moving.
const OTHER_INPUT: [&str; 3] = ["clean_one_frame", "clean_five_frames", "moving_footage"];

/// At most this many settings are tried in search of one that has an effect.
const MAX_PARAMS: usize = 40;

/// Tests every plug-in in one bundle.
pub fn test_bundle(bench: &Bench, recipe: &Recipe) -> Result<Vec<PluginReport>> {
    let (outcome, first_try, ids) = bench.list()?;
    let mut reports = Vec::new();
    if ids.is_empty() {
        let mut report = PluginReport::default();
        let (status, detail) = match end_problem(&outcome, false) {
            Some(verdict) => verdict,
            None => (Status::Error, error_line(&outcome)),
        };
        let verdict = if missing_from_this_computer(&detail) {
            (
                Status::NotRun,
                format!("this computer lacks something it needs: {detail}"),
            )
        } else {
            (status, detail)
        };
        report.add("load", verdict.0, verdict.1);
        reports.push(report);
    }
    for (id, version) in ids {
        let mut report = PluginReport {
            id,
            version,
            ..Default::default()
        };
        // Listing prints the names first, so it can still go wrong after that.
        if let Some((status, detail)) = end_verdict(&outcome, first_try) {
            report.add("listing", status, detail);
        }
        test_plugin(bench, recipe, &mut report)?;
        reports.push(report);
    }
    for check in reports.iter_mut().flat_map(|r| &mut r.checks) {
        if check.status != Status::Pass {
            let named = |name: &str| recipe.findings.iter().find(|f| f.check == name);
            let odd = check.status >= Status::Unresolved;
            check.finding = named(check.name).or(named("*").filter(|_| odd)).cloned();
        }
    }
    Ok(reports)
}

fn test_plugin(bench: &Bench, recipe: &Recipe, report: &mut PluginReport) -> Result<()> {
    let id = report.id.clone();
    let (outcome, mut props) = bench.properties(&id)?;
    if let Some((status, detail)) = end_verdict(&outcome, None) {
        report.add("properties", status, detail);
    }
    let mut contexts = props.short(CONTEXTS, "OfxImageEffectContext");
    // ofxtesthost cannot print a transition's properties, and prints nothing
    // when the plug-in crashes. ofxprobe only describes, so it may still work.
    if contexts.is_empty() {
        props = bench.probe_listing(&id, "transition")?;
        contexts = props.short(CONTEXTS, "OfxImageEffectContext");
    }
    if props.params.is_empty() && contexts.iter().any(|c| c == "Filter") {
        props.params = bench.probe_listing(&id, "filter")?.params;
    }
    report.pixel_depths = props.short(DEPTHS, "OfxBitDepth");
    report.params = props
        .params
        .iter()
        .map(|p| (p.name.clone(), p.kind.clone()))
        .collect();
    report.contexts = contexts.clone();

    let has = |name: &str| contexts.iter().any(|c| c == name);
    let (context, host) = if has("Filter") || contexts.is_empty() {
        ("filter", Host::TestHost)
    } else if has("Transition") {
        ("transition", Host::Probe)
    } else if has("Generator") {
        ("generator", Host::TestHost)
    } else if has("General") {
        ("general", Host::TestHost)
    } else {
        let detail = format!(
            "neither test host offers its contexts: {}",
            contexts.join(", ")
        );
        report.add("load", Status::Unsupported, detail);
        return Ok(());
    };
    report.tested_context = context.into();
    let base = Request {
        host,
        context: context.into(),
        depth: "Float",
        input: Input::Still,
        params: vec![],
        keys: None,
        frames: FRAME..=FRAME,
    };
    let cpu = props.effect.get("OfxImageEffectPropCPURenderSupported");
    let no_cpu = cpu.is_some_and(|v| v == &["false"]);
    let gpu_only = recipe
        .gpu_only
        .clone()
        .or(no_cpu.then(|| "the plug-in declares that it cannot render on the CPU".into()));

    let float = bench.render(&id, &base)?;
    stage_checks(report, host, &float);
    let stages = ["load", "create"].iter().filter_map(|n| report.check(n));
    if let Some(broken) = stages.into_iter().find(|c| c.status != Status::Pass) {
        let verdict = (broken.status, broken.detail.clone());
        for name in ["render_float", "render_8bit"]
            .into_iter()
            .chain(FOLLOW_UPS)
            .chain(OTHER_INPUT)
        {
            report.add(name, Status::NotRun, "it could not be created");
        }
        second_host(bench, report, &base, &verdict, &verdict, [&float, &float])?;
        unload_check(report, host, &[&float]);
        return Ok(());
    }
    if let Some(reason) = gpu_only {
        let said = plugin_message(&float.outcome).unwrap_or_default();
        let detail =
            format!("needs a graphics card, which the bench does not cover: {reason} {said}");
        let verdict = end_verdict(&float.outcome, float.first_try)
            .unwrap_or((Status::Unsupported, detail.trim().into()));
        for name in ["render_float", "render_8bit"] {
            report.add_run(name, verdict.clone(), host, &float);
        }
        for name in FOLLOW_UPS.into_iter().chain(OTHER_INPUT) {
            report.add(name, Status::NotRun, "needs a graphics card");
        }
        unload_check(report, host, &[&float]);
        return Ok(());
    }

    let float_verdict = depth_verdict(host, &float, "Float");
    if float_verdict.0 == Status::Hang {
        // Every further render would only wait for the time limit again.
        report.add_run("render_float", float_verdict.clone(), host, &float);
        for name in ["render_8bit"]
            .into_iter()
            .chain(FOLLOW_UPS)
            .chain(OTHER_INPUT)
        {
            report.add(name, Status::NotRun, "the first render hangs");
        }
        second_host(
            bench,
            report,
            &base,
            &float_verdict,
            &float_verdict,
            [&float, &float],
        )?;
        unload_check(report, host, &[&float]);
        return Ok(());
    }
    let byte_request = Request {
        depth: "Byte",
        ..base.clone()
    };
    let byte = bench.render(&id, &byte_request)?;
    let byte_verdict = depth_verdict(host, &byte, "Byte");
    let works = |v: &Verdict| v.0 <= Status::Note;
    // The first depth that works carries the other checks. A host that was
    // refused a depth renders in the plug-in's own first choice, which is
    // still a good picture to start from.
    let main = if works(&float_verdict) {
        Some((base.clone(), &float))
    } else if works(&byte_verdict) {
        Some((byte_request.clone(), &byte))
    } else {
        let other = float_verdict.0 == Status::Unsupported && float.complete();
        other.then(|| (base.clone(), &float))
    };
    report.add_run("render_float", float_verdict.clone(), host, &float);
    report.add_run("render_8bit", byte_verdict.clone(), host, &byte);

    let moving = moving_footage(bench, report, &base, main.is_some())?;
    let mut unloaded = vec![main.as_ref().map_or(&float, |(_, run)| *run)];
    let sequence;
    match &main {
        Some((request, first)) => {
            let frames = FRAME..=FRAME + 4;
            sequence = bench.render(
                &id,
                &Request {
                    frames,
                    ..request.clone()
                },
            )?;
            follow_ups(
                bench,
                report,
                &props,
                request,
                [first, &sequence],
                moving.as_ref(),
            )?;
            warnings(report, first);
            unloaded.push(&sequence);
        }
        None => {
            for name in FOLLOW_UPS {
                report.add(name, Status::NotRun, "the basic render did not work");
            }
        }
    }

    // A picture without noise, as titles and graphics are.
    if context == "generator" {
        for name in ["clean_one_frame", "clean_five_frames"] {
            report.add(name, Status::NotApplicable, "a generator has no input");
        }
    } else {
        let depth = main.as_ref().map_or("Float", |(r, _)| r.depth);
        // A plug-in may take another path when its clip has no other frames.
        for (name, last) in [("clean_one_frame", FRAME), ("clean_five_frames", FRAME + 4)] {
            let request = Request {
                input: Input::Clean,
                depth,
                frames: FRAME..=last,
                ..base.clone()
            };
            let run = bench.render(&id, &request)?;
            report.add_run(name, render_verdict(host, &run), host, &run);
        }
    }

    second_host(
        bench,
        report,
        &base,
        &byte_verdict,
        &float_verdict,
        [&byte, &float],
    )?;
    unload_check(report, host, &unloaded);
    Ok(())
}

/// Load, describe and create, read from the log of the first render.
fn stage_checks(report: &mut PluginReport, host: Host, run: &Rendered) {
    let stages: [(&'static str, &[&str]); 2] = [
        ("load", &["OfxActionLoad", "OfxActionDescribe"]),
        (
            "create",
            &[
                "OfxImageEffectActionDescribeInContext",
                "OfxActionCreateInstance",
            ],
        ),
    ];
    for (name, actions) in stages {
        let verdict = match host {
            Host::Probe if run.outcome.stdout.contains("instance from ") || run.complete() => {
                (Status::Pass, String::new())
            }
            Host::Probe => failure(run),
            Host::TestHost => {
                let status = |a: &&str| action_status(&run.outcome.stderr, a);
                let bad = actions
                    .iter()
                    .find(|a| !status(a).is_some_and(|s| is_good(&s)));
                match bad {
                    None => (Status::Pass, String::new()),
                    Some(action) => match status(action) {
                        Some(s) => (Status::Error, format!("{action} returned {s}")),
                        None => failure(run),
                    },
                }
            }
        };
        let failed = verdict.0 != Status::Pass;
        report.add_run(name, verdict, host, run);
        if failed && name == "load" {
            report.add("create", Status::NotRun, "it did not load");
            break;
        }
    }
}

fn is_good(status: &str) -> bool {
    status == "kOfxStatOK" || status == "kOfxStatReplyDefault"
}

/// Destroying the instance, unloading, and the process ending normally. The
/// worst of the given runs counts.
fn unload_check(report: &mut PluginReport, host: Host, runs: &[&Rendered]) {
    let all = runs.iter().map(|run| (unload_verdict(host, run), run));
    if let Some((verdict, run)) = all.max_by_key(|(verdict, _)| verdict.0) {
        report.add_run("unload", verdict, host, run);
    }
}

fn unload_verdict(host: Host, run: &Rendered) -> Verdict {
    let o = &run.outcome;
    let destroyed = action_status(&o.stderr, "OfxActionDestroyInstance");
    let unloaded = action_status(&o.stderr, "OfxActionUnload");
    match (host, o.end, &destroyed, &unloaded) {
        (Host::Probe, End::Exit(0), ..) => (Status::Pass, "the process ended normally".to_string()),
        (Host::TestHost, End::Exit(_), Some(d), Some(u)) if is_good(d) && is_good(u) => {
            (Status::Pass, String::new())
        }
        (Host::TestHost, End::Exit(_), Some(d), Some(u)) => (
            Status::Error,
            format!("destroy returned {d}, unload returned {u}"),
        ),
        // The pictures were finished, so whatever went wrong came afterwards.
        (_, End::Signal(_) | End::Timeout, ..) if run.complete() => failure(run),
        _ => (
            Status::NotRun,
            "the run ended before the plug-in was unloaded".into(),
        ),
    }
}

/// Judges a render at the default settings.
fn render_verdict(host: Host, run: &Rendered) -> Verdict {
    let verdict = sound_verdict(host, run);
    if verdict.0 <= Status::Note && run.pictures.iter().flatten().any(Picture::is_black) {
        return (Status::Unresolved, "the output is completely black".into());
    }
    verdict
}

/// Judges a render on its own, whatever the picture shows. At other settings a
/// black picture can be right.
fn sound_verdict(host: Host, run: &Rendered) -> Verdict {
    if let Some(verdict) = end_verdict(&run.outcome, run.first_try) {
        return verdict;
    }
    if !run.complete() {
        return failure(run);
    }
    let pictures = || run.pictures.iter().flatten();
    let log = &run.outcome.stderr;
    if let Some(line) = log.lines().find(|l| l.contains("wrote outside the bounds")) {
        return (Status::Fail, line.trim_start_matches([' ', '!']).into());
    }
    let bad: usize = pictures().map(Picture::non_finite).sum();
    if bad > 0 {
        let total: usize = pictures().map(|p| p.rgb.len()).sum();
        let detail = format!("{bad} of {total} color values are not numbers (NaN or infinity)");
        return (Status::Fail, detail);
    }
    let untouched = host == Host::TestHost && !run.outcome.stdout.lines().any(has_ink);
    if untouched && pictures().any(Picture::is_black) {
        return (
            Status::Fail,
            "the output is empty: nothing was written to it".into(),
        );
    }
    if let Some(p) = pictures().find(|p| (p.width, p.height) != (WIDTH, HEIGHT)) {
        let detail = format!(
            "the plug-in declared an output of {}x{} for a {WIDTH}x{HEIGHT} picture",
            p.width, p.height
        );
        return (Status::Note, detail);
    }
    (Status::Pass, String::new())
}

/// A crash or hang of the host process, also when it came after the pictures
/// were finished or in only one of two tries: a fault that comes and goes is a
/// fault.
fn end_verdict(outcome: &Outcome, first_try: Option<End>) -> Option<Verdict> {
    end_problem(outcome, first_try.is_some()).or(match first_try? {
        End::Signal(_) => Some((Status::Crash, "crashed in one of two tries".into())),
        End::Timeout => Some((
            Status::Unresolved,
            "one of two tries ran into the time limit".into(),
        )),
        End::Exit(_) => None,
    })
}

/// Whether a "pixel (x,y) = r,g,b,a" line shows anything but zeros.
fn has_ink(line: &str) -> bool {
    let Some((_, values)) = line
        .trim()
        .strip_prefix("pixel (")
        .and_then(|l| l.split_once(" = "))
    else {
        return false;
    };
    let values = values.split_whitespace().next().unwrap_or("");
    values
        .split(',')
        .any(|v| v.parse::<f32>().is_ok_and(|v| v != 0.0))
}

/// render_verdict, and whether the plug-in really worked at the asked depth.
fn depth_verdict(host: Host, run: &Rendered, depth: &str) -> Verdict {
    let used = match host {
        Host::TestHost => run
            .outcome
            .stdout
            .lines()
            .find(|l| l.contains(": rendered ") || l.contains(": frame "))
            .and_then(|l| l.split("OfxBitDepth").nth(1))
            .and_then(|l| l.split_whitespace().next())
            .map(String::from),
        Host::Probe => run
            .outcome
            .stdout
            .lines()
            .chain(run.outcome.stderr.lines())
            .find_map(|l| l.split_once("does not support OfxBitDepth"))
            .map(|_| "another one".to_string()),
    };
    match used {
        Some(used) if used != depth => {
            end_verdict(&run.outcome, run.first_try).unwrap_or_else(|| {
                let detail = format!("the plug-in does not offer it (used: {used})");
                (Status::Unsupported, detail)
            })
        }
        _ => render_verdict(host, run),
    }
}

/// Explains a run that did not deliver its pictures (or broke afterwards).
fn failure(run: &Rendered) -> Verdict {
    if let Some(verdict) = end_problem(&run.outcome, run.first_try.is_some()) {
        return verdict;
    }
    let error = error_line(&run.outcome);
    if error.is_empty() {
        return (
            Status::Error,
            "the process ended early without an error message".into(),
        );
    }
    let said = plugin_message(&run.outcome).map(|m| format!("; it said: {m}"));
    (Status::Error, error + &said.unwrap_or_default())
}

fn end_problem(outcome: &Outcome, twice: bool) -> Option<Verdict> {
    let times = if twice { " (in both of two tries)" } else { "" };
    match outcome.end {
        End::Exit(_) => None,
        End::Timeout => {
            let last =
                outcome.stderr.lines().rev().find_map(|l| {
                    Some(l.strip_prefix("  . Ofx")?.split_once(" -> ")?.0.to_string())
                });
            let after = last
                .map(|a| format!(", last finished action Ofx{a}"))
                .unwrap_or_default();
            let seconds = outcome.seconds.round();
            Some((
                Status::Hang,
                format!("no answer within {seconds} seconds{after}{times}"),
            ))
        }
        End::Signal(signal) => {
            let line = outcome
                .stderr
                .lines()
                .find_map(|l| l.strip_prefix("FATAL: "));
            let what = line.map_or(format!("signal {signal}"), String::from);
            Some((Status::Crash, format!("{what}{times}")))
        }
    }
}

/// The host's own error message.
fn error_line(outcome: &Outcome) -> String {
    let lines = || outcome.stderr.lines().chain(outcome.stdout.lines());
    lines()
        .find_map(|l| l.strip_prefix("ERROR: "))
        .or_else(|| lines().find(|l| l.contains("failed")))
        .unwrap_or("")
        .trim()
        .into()
}

/// The last thing the plug-in itself told the user.
fn plugin_message(outcome: &Outcome) -> Option<String> {
    let line = |l: &str| {
        let text = l.trim();
        if let Some(said) = text.strip_prefix("plugin said: ") {
            return Some(said.to_string());
        }
        let rest = text
            .strip_prefix("plugin ")?
            .strip_prefix("persistent ")
            .or(text.strip_prefix("plugin "))?;
        let (kind, said) = rest
            .strip_prefix("message [OfxMessage")?
            .split_once("]: ")?;
        let loud = ["Error", "Fatal", "Warning", "Message"]
            .iter()
            .any(|k| kind.starts_with(k));
        loud.then(|| said.to_string())
    };
    let mut lines = outcome.stderr.lines().chain(outcome.stdout.lines()).rev();
    let message = lines.find_map(line)?;
    Some(message.chars().take(300).collect())
}

fn missing_from_this_computer(error: &str) -> bool {
    error.contains("cannot open shared object file") || error.contains("not found (required by")
}

/// The checks that compare pictures with each other.
fn follow_ups(
    bench: &Bench,
    report: &mut PluginReport,
    props: &Properties,
    request: &Request,
    [first, sequence]: [&Rendered; 2],
    moving: Option<&(Request, Rendered)>,
) -> Result<()> {
    let id = report.id.clone();
    let host = request.host;
    let Some(Some(base)) = first.pictures.first() else {
        return Ok(());
    };

    // Changed, or identity as declared.
    let input = bench.input('a', FRAME)?;
    let identity = first
        .outcome
        .stderr
        .contains("plugin reports identity from clip")
        || first.outcome.stdout.contains("identity");
    let effect = match (
        request.context.as_str(),
        base.differs_from(&input),
        identity,
    ) {
        ("generator", ..) => (Status::Pass, "it made a picture".into()),
        (_, true, false) => (Status::Pass, "the picture changed".into()),
        (_, false, true) => (
            Status::Pass,
            "unchanged at the default settings, as the plug-in declares".into(),
        ),
        ("transition", true, true) => (Status::Pass, "the picture changed".into()),
        (_, true, true) => (
            Status::Unresolved,
            "declared as unchanged, but the picture differs".into(),
        ),
        (_, false, false) => (
            Status::Note,
            "unchanged at the default settings, and it does not say so".into(),
        ),
    };
    report.effect_seen |= request.context == "generator" || base.differs_from(&input);
    report.add_run("effect", effect, host, first);

    let again = bench.render(&id, request)?;
    let repeats = again
        .pictures
        .first()
        .and_then(Option::as_ref)
        .map(|p| base.difference(p));
    let steady = repeats == Some(Some(0.0));
    let sound = sound_verdict(host, &again);
    let verdict = match repeats {
        _ if sound.0 >= Status::Unresolved => sound,
        Some(Some(0.0)) => (Status::Pass, "identical".into()),
        Some(Some(d)) => (
            Status::Note,
            format!("two runs differ by up to {:.1} of 255 levels", d * 255.0),
        ),
        Some(None) => (
            Status::Unresolved,
            "two runs gave pictures of different sizes".into(),
        ),
        None => failure(&again),
    };
    report.add_run("repeat", verdict, host, &again);

    let last = FRAME + 4;
    let mut verdict = render_verdict(host, sequence);
    if verdict.0 == Status::Pass {
        verdict.1 = format!("{} frames in one go", sequence.pictures.len());
    }
    if request.context == "transition" && verdict.0 == Status::Pass {
        let mut pictures = sequence.pictures.iter().flatten();
        let start = pictures.next();
        if !pictures.any(|p| start.is_some_and(|s| s.differs_from(p))) {
            verdict = (
                Status::Unresolved,
                "the picture never changed during the transition".into(),
            );
        }
    }
    report.add_run("sequence", verdict, host, sequence);

    if !steady {
        for name in ["parameter", "animation"] {
            let detail = "cannot be judged, because two equal runs already differ";
            report.add(name, Status::NotRun, detail);
        }
        return Ok(());
    }

    // A still picture gives a denoiser or a datamosh nothing to do, so the
    // moving footage gets a try as well.
    let mut setups = vec![(request.clone(), base.clone())];
    if let Some((request, _)) = moving {
        let request = Request {
            frames: FRAME..=FRAME,
            ..request.clone()
        };
        let run = bench.render(&id, &request)?;
        let verdict = sound_verdict(request.host, &run);
        if verdict.0 >= Status::Unresolved {
            report.add_run("parameter", verdict, request.host, &run);
            report.add(
                "animation",
                Status::NotRun,
                "the parameter check did not pass",
            );
            return Ok(());
        }
        setups.extend(
            run.pictures
                .into_iter()
                .flatten()
                .map(|p| (request.clone(), p)),
        );
    }
    let mut search = Search::Nothing(0);
    // Numbers first, because only they can be animated afterwards.
    for numbers in [true, false] {
        for (n, (request, base)) in setups.iter().enumerate() {
            if let Search::Nothing(before) = search {
                search = find_parameter(bench, report, props, request, base, numbers)?;
                // The same settings again, on other footage, are not counted twice.
                if let Search::Nothing(tried) = &mut search {
                    *tried = before + if n == 0 { *tried } else { 0 };
                }
            }
        }
    }
    let (name, value) = match search {
        Search::Found(name, value) => (name, value),
        Search::Problem => {
            report.add(
                "animation",
                Status::NotRun,
                "the parameter check did not pass",
            );
            return Ok(());
        }
        Search::Nothing(0) => {
            for name in ["parameter", "animation"] {
                report.add(
                    name,
                    Status::NotApplicable,
                    "it has no parameter the bench can set",
                );
            }
            return Ok(());
        }
        Search::Nothing(tried) => {
            let detail = format!(
                "none of {tried} settings changed the picture; inputs tried: {}",
                setups.len()
            );
            report.add("parameter", Status::Unresolved, detail);
            report.add(
                "animation",
                Status::NotRun,
                "no parameter with an effect was found",
            );
            return Ok(());
        }
    };

    let param = props.params.iter().find(|p| p.name == name);
    let number = param.filter(|p| p.is_number() && p.animates && p.default.len() == value.len());
    let Some(param) = number else {
        let detail = format!("the parameter found, {name}, is not a number that can be animated");
        report.add("animation", Status::NotRun, detail);
        return Ok(());
    };
    let keys = vec![(FRAME, param.default.clone()), (last, value)];
    let still = (request.clone(), sequence);
    let setups = std::iter::once(still).chain(moving.map(|(r, run)| (r.clone(), run)));
    let mut last_result = None;
    for (request, plain) in setups {
        let keys = Some((name.clone(), keys.clone()));
        let run = bench.render(
            &id,
            &Request {
                keys,
                frames: FRAME..=last,
                ..request.clone()
            },
        )?;
        let verdict = animation_verdict(&name, &run, plain, request.host);
        let done =
            verdict.0 != Status::Unresolved || end_verdict(&run.outcome, run.first_try).is_some();
        last_result = Some((verdict, request.host, run));
        if done {
            break;
        }
    }
    if let Some((verdict, host, run)) = last_result {
        report.add_run("animation", verdict, host, &run);
    }
    Ok(())
}

enum Search {
    /// The name and value that changed the picture, already reported.
    Found(String, Vec<f64>),
    /// How many settings were tried in vain.
    Nothing(usize),
    /// A setting led to a crash, a hang or a bad picture, already reported.
    Problem,
}

/// Tries one kind of setting, in the plug-in's own order, until one changes the
/// picture.
fn find_parameter(
    bench: &Bench,
    report: &mut PluginReport,
    props: &Properties,
    request: &Request,
    base: &Picture,
    numbers: bool,
) -> Result<Search> {
    // The host drives Transition itself.
    let usable = |p: &&Param| p.usable && p.is_number() == numbers && p.name != "Transition";
    let mut candidates: Vec<_> = (props.params.iter().filter(usable))
        .filter_map(|p| Some((p.name.clone(), p.other_value()?)))
        .collect();
    candidates.truncate(MAX_PARAMS);
    let tried = candidates.len();
    for (name, value) in candidates {
        let text = join(&value, ",");
        let params = vec![(name.clone(), text.clone())];
        let run = bench.render(
            &report.id,
            &Request {
                params,
                ..request.clone()
            },
        )?;
        let verdict = sound_verdict(request.host, &run);
        if verdict.0 >= Status::Unresolved {
            let detail = format!("with {name} = {text}: {}", verdict.1);
            report.add_run("parameter", (verdict.0, detail), request.host, &run);
            return Ok(Search::Problem);
        }
        if run.pictures.iter().flatten().any(|p| p.differs_from(base)) {
            let detail = format!("{name} = {text} changed the picture");
            report.add_run("parameter", (Status::Pass, detail), request.host, &run);
            report.effect_seen = true;
            return Ok(Search::Found(name, value));
        }
    }
    Ok(Search::Nothing(tried))
}

/// Compares an animated sequence with the same frames without animation. The
/// picture may change over time for other reasons too, so that is the yardstick.
fn animation_verdict(name: &str, animated: &Rendered, plain: &Rendered, host: Host) -> Verdict {
    let verdict = sound_verdict(host, animated);
    if verdict.0 != Status::Pass {
        return verdict;
    }
    if !plain.complete() {
        return (
            Status::NotRun,
            "there is no plain sequence to compare with".into(),
        );
    }
    let mut differs = (animated.pictures.iter().flatten())
        .zip(plain.pictures.iter().flatten())
        .map(|(a, b)| a.differs_from(b));
    match (differs.next(), differs.any(|d| d)) {
        (Some(false), true) => (Status::Pass, format!("{name} animated over 5 frames")),
        (_, false) => (
            Status::Unresolved,
            format!("animating {name} made no difference"),
        ),
        _ => (
            Status::Note,
            format!("animating {name} works, but also changed the frame that kept its value"),
        ),
    }
}

/// What ofxtesthost warned about in a render that worked.
fn warnings(report: &mut PluginReport, run: &Rendered) {
    let mut seen: Vec<&str> = Vec::new();
    for line in run
        .outcome
        .stderr
        .lines()
        .filter_map(|l| l.strip_prefix("  ! "))
    {
        // Lines that only differ in their numbers are one warning.
        let shape = |l: &str| l.replace(|c: char| c.is_ascii_digit() || c == '-', "");
        if seen.len() < 5 && !seen.iter().any(|s| shape(s) == shape(line)) {
            seen.push(line);
        }
    }
    if !seen.is_empty() {
        report.add("warnings", Status::Note, seen.join(" / "));
    }
}

/// Five frames of a moving picture, in the second host.
fn moving_footage(
    bench: &Bench,
    report: &mut PluginReport,
    base: &Request,
    works: bool,
) -> Result<Option<(Request, Rendered)>> {
    let name = "moving_footage";
    if base.context == "generator" {
        report.add(name, Status::NotApplicable, "a generator has no input");
    } else if base.context == "transition" {
        report.add(
            name,
            Status::NotApplicable,
            "the sequence check already uses moving footage",
        );
    } else if !works {
        report.add(name, Status::NotRun, "the basic render did not work");
    } else {
        let request = Request {
            host: Host::Probe,
            input: Input::Moving,
            frames: FRAME..=FRAME + 4,
            ..base.clone()
        };
        let run = bench.render(&report.id, &request)?;
        let mut verdict = render_verdict(Host::Probe, &run);
        if verdict.0 == Status::Pass {
            let mut pictures = run.pictures.iter().flatten();
            let first = pictures.next();
            let moved = pictures.any(|p| first.is_some_and(|f| f.differs_from(p)));
            let mut changed = false;
            for (frame, picture) in request.frames.clone().zip(run.pictures.iter().flatten()) {
                changed |= picture.differs_from(&bench.input('c', frame)?);
            }
            report.effect_seen |= changed;
            verdict = match (moved, changed) {
                (true, true) => (Status::Pass, "5 frames, and the picture changed".into()),
                (true, false) => (Status::Pass, "5 frames, passed on unchanged".into()),
                _ => (
                    Status::Unresolved,
                    "the footage moves but the output does not".into(),
                ),
            };
        }
        report.add_run(name, verdict, Host::Probe, &run);
        return Ok(run.complete().then_some((request, run)));
    }
    Ok(None)
}

/// The same frame in both hosts. It says who agrees, not who is right.
fn second_host(
    bench: &Bench,
    report: &mut PluginReport,
    base: &Request,
    byte_verdict: &Verdict,
    float_verdict: &Verdict,
    [byte, float]: [&Rendered; 2],
) -> Result<()> {
    if base.host == Host::Probe {
        let detail = "only one of the two hosts can run a transition";
        report.add("second_host", Status::NotRun, detail);
        return Ok(());
    }
    let (depth, verdict, mine) = if byte_verdict.0 == Status::Unsupported {
        ("Float", float_verdict, float)
    } else {
        ("Byte", byte_verdict, byte)
    };
    let request = Request {
        host: Host::Probe,
        depth,
        ..base.clone()
    };
    let run = bench.render(&report.id, &request)?;
    let theirs = render_verdict(Host::Probe, &run);
    let picture = |r: &Rendered| r.pictures.first().cloned().flatten().map(|p| p.to_8bit());
    let ended = end_verdict(&run.outcome, run.first_try);
    let verdict = match (verdict.0.is_problem(), theirs.0.is_problem()) {
        _ if ended.is_some() => ended.unwrap_or(theirs),
        (true, true) => (
            Status::Note,
            format!("has a problem in this host too: {}", theirs.1),
        ),
        (true, false) => (
            Status::Note,
            "works in this host, so the cause may be on either side".into(),
        ),
        (false, true) => (
            Status::Unresolved,
            format!("works in ofxtesthost but not in this host: {}", theirs.1),
        ),
        (false, false) => match (picture(mine), picture(&run)) {
            (Some(a), Some(b)) => match a.difference(&b).map(|d| (d * 255.0).round()) {
                Some(d) if d <= 1.0 => (Status::Pass, "both hosts give the same picture".into()),
                Some(d) => (
                    Status::Note,
                    format!("the two hosts differ by up to {d} of 255 levels"),
                ),
                None => (
                    Status::Note,
                    "the two hosts give pictures of different sizes".into(),
                ),
            },
            _ => (Status::NotRun, "a picture is missing".into()),
        },
    };
    report.add_run("second_host", verdict, Host::Probe, &run);
    Ok(())
}
