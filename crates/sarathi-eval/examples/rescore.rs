// SPDX-License-Identifier: Apache-2.0
//! Re-score a finished measurement offline with the current [`Structural`] check, without calling a model.
//!
//! ```text
//! cargo run -p sarathi-eval --example rescore -- <briefs.jsonl> <records dir> <artifacts dir> [id,id,...]
//! ```
//!
//! `<records dir>` holds `<arm>/<brief>/<run>.json` run records; `<artifacts dir>` holds the host's
//! `<arm>/<brief>-<run>.json` files with a `proposal` (any version), a `changes` list, the final `reply` and
//! `ran_out`. A version-1 run whose `changes` is empty and that finished (`ran_out` false) gets its `reply` as
//! `no_change_reason`, as a version-2 host writes it: a run cut off by a step or budget cap ends on a stock reply, which
//! is no reason. The listed brief ids are treated as `no_change_ok`.
//!
//! Prints the baseline (the check with the briefs as written, which must reproduce every recorded verdict) and every
//! verdict the listed `no_change_ok` briefs change, then the accepted count per arm before and after.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use sarathi_eval::brief::{Brief, parse_brief_set};
use sarathi_eval::metrics::RunRecord;
use sarathi_eval::runner::HarnessOutput;
use sarathi_eval::structural::Structural;

type Res<T> = Result<T, String>;

fn read_json(path: &Path) -> Res<serde_json::Value> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The host proposal of one run as the artifact text. A version-1 proposal gets `no_change_reason` from the reply when
/// the run changed nothing and finished (an artifact without `ran_out` is taken as cut off: no reason); a later one is
/// used as the host wrote it.
fn artifact_text(artifact: &serde_json::Value) -> Res<String> {
    let mut proposal = artifact
        .get("proposal")
        .cloned()
        .ok_or("artifact has no proposal")?;
    let unchanged = artifact
        .get("changes")
        .and_then(serde_json::Value::as_array)
        .is_none_or(Vec::is_empty);
    let finished = artifact
        .get("ran_out")
        .and_then(serde_json::Value::as_bool)
        .is_some_and(|ran_out| !ran_out);
    let reply = artifact
        .get("reply")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    // A version-2 or later host wrote its own `no_change_reason` (and later fields a version-2 proposal may not
    // carry): only a version-1 proposal is filled in.
    let v1 = proposal
        .get("proposal")
        .and_then(serde_json::Value::as_u64)
        .is_some_and(|v| v < 2);
    if let Some(obj) = proposal.as_object_mut()
        && v1
        && unchanged
        && finished
        && !reply.trim().is_empty()
    {
        obj.insert("proposal".into(), 2.into());
        obj.insert("no_change_reason".into(), reply.into());
    }
    serde_json::to_string(&proposal).map_err(|e| e.to_string())
}

/// The artifact `file` of `arm`'s second rung: the one `<arm>-<rung>` directory under `artifacts` that holds it.
/// A directory named after a direct arm of the pass (`direct`, e.g. slot `ladder-control` next to `ladder`) is
/// never a second rung, whatever its prefix.
fn second_rung(
    artifacts: &Path,
    arm: &str,
    file: &str,
    direct: &BTreeSet<String>,
) -> Res<Option<std::path::PathBuf>> {
    let prefix = format!("{arm}-");
    let mut found = Vec::new();
    for d in std::fs::read_dir(artifacts).map_err(|e| format!("{}: {e}", artifacts.display()))? {
        let d = d.map_err(|e| e.to_string())?.path();
        let named = d
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(&prefix) && !direct.contains(n));
        if named && d.join(file).is_file() {
            found.push(d.join(file));
        }
    }
    match found.len() {
        0 | 1 => Ok(found.pop()),
        _ => Err(format!("{arm} {file}: more than one second-rung artifact")),
    }
}

#[derive(Default)]
struct ArmCount {
    runs: u32,
    recorded: u32,
    after: u32,
}

fn run(args: &[String]) -> Res<()> {
    let [briefs_path, records, artifacts, rest @ ..] = args else {
        return Err(
            "usage: rescore <briefs.jsonl> <records dir> <artifacts dir> [id,id,...]".into(),
        );
    };
    let ok_ids: Vec<&str> = rest
        .first()
        .map(|s| s.split(',').filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let text = std::fs::read_to_string(briefs_path).map_err(|e| format!("{briefs_path}: {e}"))?;
    let briefs: BTreeMap<String, Brief> = parse_brief_set(&text)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|b| (b.id.clone(), b))
        .collect();
    for id in &ok_ids {
        if !briefs.contains_key(*id) {
            return Err(format!("no brief `{id}` in {briefs_path}"));
        }
    }
    let check = Structural::default();
    let mut arms: BTreeMap<String, ArmCount> = BTreeMap::new();
    let mut mismatches = 0u32;
    let mut paths = Vec::new();
    let mut direct = BTreeSet::new();
    for arm in std::fs::read_dir(records).map_err(|e| format!("{records}: {e}"))? {
        let arm = arm.map_err(|e| e.to_string())?.path();
        for brief in std::fs::read_dir(&arm).map_err(|e| e.to_string())? {
            for rec in std::fs::read_dir(brief.map_err(|e| e.to_string())?.path())
                .map_err(|e| e.to_string())?
            {
                paths.push(rec.map_err(|e| e.to_string())?.path());
            }
        }
    }
    paths.sort();
    let mut recs = Vec::with_capacity(paths.len());
    for path in paths {
        let rec: RunRecord = serde_json::from_value(read_json(&path)?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        direct.insert(rec.arm.clone());
        recs.push((path, rec));
    }
    for (path, rec) in recs {
        let count = arms.entry(rec.arm.clone()).or_default();
        count.runs += 1;
        count.recorded += u32::from(rec.accepted);
        if rec.error.is_some() {
            continue;
        }
        let brief = briefs.get(&rec.brief).ok_or_else(|| {
            format!(
                "{}: brief `{}` is not in the set",
                path.display(),
                rec.brief
            )
        })?;
        let file = format!("{}-{}.json", rec.brief, rec.run);
        // A ladder run that escalated is judged on its second rung, whose artifact the host keeps in a sibling
        // directory `<arm>-<rung>`; the record's operation counts are that rung's.
        let rung = if rec.escalation.is_some() {
            second_rung(Path::new(artifacts), &rec.arm, &file, &direct)?
        } else {
            None
        };
        let art =
            read_json(&rung.unwrap_or_else(|| Path::new(artifacts).join(&rec.arm).join(&file)))?;
        let out = HarnessOutput {
            artifact: artifact_text(&art)?,
            valid_ops: rec.valid_ops,
            total_ops: rec.total_ops,
            usage: rec.usage,
            steps: rec.steps,
            wall_ms: rec.wall_ms,
            escalation: rec.escalation.clone().map(Box::new),
        };
        let base = check.check(brief, &out);
        if base.is_ok() != rec.accepted {
            mismatches += 1;
            println!(
                "BASELINE MISMATCH {} {} run {}: recorded {}, now {base:?}",
                rec.arm, rec.brief, rec.run, rec.accepted
            );
        }
        let mut flagged = brief.clone();
        flagged.no_change_ok = brief.no_change_ok || ok_ids.contains(&brief.id.as_str());
        let after = check.check(&flagged, &out);
        count.after += u32::from(after.is_ok());
        if after.is_ok() != base.is_ok() {
            println!(
                "FLIP {} {} run {}: {} -> {} (valid_ops {}, total_ops {}){}",
                rec.arm,
                rec.brief,
                rec.run,
                if base.is_ok() { "accepted" } else { "refused" },
                match &after {
                    Ok(()) => "accepted".to_owned(),
                    Err(e) => format!("refused: {e}"),
                },
                rec.valid_ops,
                rec.total_ops,
                base.err()
                    .map(|e| format!("; was: {e}"))
                    .unwrap_or_default(),
            );
        } else if flagged.no_change_ok && !brief.no_change_ok && after.is_err() {
            println!(
                "STILL REFUSED {} {} run {}: {}",
                rec.arm,
                rec.brief,
                rec.run,
                after.err().map(|e| e.to_string()).unwrap_or_default()
            );
        }
    }
    println!("baseline mismatches: {mismatches}");
    println!("arm\truns\trecorded\tafter");
    for (arm, c) in &arms {
        println!("{arm}\t{}\t{}\t{}", c.runs, c.recorded, c.after);
    }
    if mismatches > 0 {
        return Err(format!(
            "{mismatches} recorded verdicts were not reproduced"
        ));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rescore: {e}");
            ExitCode::FAILURE
        }
    }
}
