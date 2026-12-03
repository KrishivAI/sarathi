// SPDX-License-Identifier: Apache-2.0
//! Re-score a finished measurement offline with the current [`Structural`] check, without calling a model.
//!
//! ```text
//! cargo run -p sarathi-eval --example rescore -- <briefs.jsonl> <run.json> <records dir> <artifacts dir> [id,id,...]
//! ```
//!
//! `<run.json>` is the run configuration of the measurement: an escalated run's second rung is the slot its slot's
//! `escalate_to` names, so its artifacts are in exactly `<arm>-<rung slot>` (never found by a name prefix).
//! `<records dir>` holds `<arm>/<brief>/<run>.json` run records; `<artifacts dir>` holds the host's
//! `<arm>/<brief>-<run>.json` files with a `proposal` (any version), a `changes` list, the final `reply` and
//! `ran_out`. A version-1 run whose `changes` is empty and that finished (`ran_out` false) gets its `reply` as
//! `no_change_reason`, as a version-2 host writes it: a run cut off by a step or budget cap ends on a stock reply, which
//! is no reason. The listed brief ids are treated as `no_change_ok`.
//!
//! Prints the baseline (the check with the briefs as written, which must reproduce every recorded verdict) and every
//! verdict the listed `no_change_ok` briefs change, then the accepted count per arm before and after.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use sarathi_eval::brief::{Brief, parse_brief_set};
use sarathi_eval::config::RunConfig;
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

/// The directory of `rec`'s second rung: `<arm>-<rung slot>`, the rung slot being what the configuration's
/// `escalate_to` names for `rec`'s slot. Two arms that both escalate (`ladder` and `ladder-control`) get distinct
/// directories, whatever their names share.
fn rung_dir(cfg: &RunConfig, rec: &RunRecord) -> Res<String> {
    cfg.check_escalation(rec)
        .map_err(|e| format!("{} {} run {}: {e}", rec.arm, rec.brief, rec.run))?;
    let to = cfg
        .slot(&rec.slot)
        .and_then(|s| s.escalate_to.as_deref())
        .ok_or_else(|| {
            format!(
                "{}: slot `{}` is not in the run configuration",
                rec.arm, rec.slot
            )
        })?;
    Ok(format!("{}-{to}", rec.arm))
}

#[derive(Default)]
struct ArmCount {
    runs: u32,
    recorded: u32,
    after: u32,
}

fn run(args: &[String]) -> Res<()> {
    let [briefs_path, run_path, records, artifacts, rest @ ..] = args else {
        return Err(
            "usage: rescore <briefs.jsonl> <run.json> <records dir> <artifacts dir> [id,id,...]"
                .into(),
        );
    };
    let cfg = RunConfig::from_json(
        &std::fs::read_to_string(run_path).map_err(|e| format!("{run_path}: {e}"))?,
    )
    .map_err(|e| format!("{run_path}: {e}"))?;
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
        // A ladder run that escalated is judged on its second rung, whose artifact the host keeps in the sibling
        // directory `<arm>-<rung slot>`; the record's operation counts are that rung's.
        let dir = if rec.escalation.is_some() {
            rung_dir(&cfg, &rec)?
        } else {
            rec.arm.clone()
        };
        let art = read_json(&Path::new(artifacts).join(dir).join(&file))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> RunConfig {
        let slot = |name: &str, to: Option<&str>, arm: bool| {
            serde_json::json!({"slot": name, "model": format!("m-{name}"), "native_tools": true, "cap_usd": 1,
                "price": {"input": 1, "output": 1, "cached_input": 1, "cache_write": 1},
                "escalate_to": to, "arm": arm})
        };
        let c = serde_json::json!({"version": 2, "runs": 1, "harnesses": ["h"], "total_cap_usd": 4, "slots": [
            slot("strong", None, false), slot("ladder", Some("strong"), true),
            slot("ladder-control", Some("strong"), true), slot("plain", None, true)]});
        RunConfig::from_json(&c.to_string()).expect("config")
    }

    fn rec(slot: &str, escalated: bool) -> RunRecord {
        let mut r: RunRecord = serde_json::from_value(serde_json::json!({"version": 2, "arm": format!("h.{slot}"),
            "slot": slot, "model": format!("m-{slot}"), "brief": "b", "run": 0, "accepted": true,
            "valid_ops": 1, "total_ops": 1, "usage": {"input_tokens": 1, "output_tokens": 1, "cached_input_tokens": 0, "cache_write_input_tokens": 0}, "steps": 1, "wall_ms": 1, "purpose": "measure"}))
        .expect("record");
        if escalated {
            r.escalation =
                serde_json::from_value(serde_json::json!({"model": "m-strong", "reason": "r",
                "usage": {"input_tokens": 1, "output_tokens": 1, "cached_input_tokens": 0, "cache_write_input_tokens": 0}, "steps": 1, "wall_ms": 1}))
                .expect("escalation");
        }
        r
    }

    #[test]
    fn two_escalating_arms_with_a_shared_prefix_get_their_own_rung() {
        let c = cfg();
        assert_eq!(
            rung_dir(&c, &rec("ladder", true)).as_deref(),
            Ok("h.ladder-strong")
        );
        assert_eq!(
            rung_dir(&c, &rec("ladder-control", true)).as_deref(),
            Ok("h.ladder-control-strong")
        );
    }

    #[test]
    fn an_escalation_the_configuration_does_not_allow_is_refused() {
        assert!(rung_dir(&cfg(), &rec("plain", true)).is_err());
    }
}
