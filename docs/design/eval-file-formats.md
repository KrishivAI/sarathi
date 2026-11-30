# Eval crate: on-disk formats

`sarathi-eval` reads and writes three file formats. Each carries (or should carry) a version, and a reader of version N
reads N and N-1. Version 1 is the first of each, so no N-1 exists yet; the rules below say what a change must do.

## Brief set (`*.jsonl`)

- Line 1 is the header `{"sarathi_brief_set": 3}`; every further line is one brief. Written version: `BRIEF_SET_VERSION`.
- Brief fields: `id` (unique, a plain path component), `split` (`tuning` | `measurement`), `site_context`, `text`,
  `allowed_models` (the *slots* a brief may run on, such as `strong`; not model ids), `acceptance` (name of the check), and from version 2 an optional `fault` (a fault the harness must inject, e.g.
  `malformed_steps`), and from version 3 an optional `no_change_ok` (true when the starter check found that leaving the
  site as it is answers the brief; false when absent). Version 1 and 2 sets still read.
- Unknown fields are refused (`deny_unknown_fields`) in the header and in every brief, so a newer file is never read
  silently as an older one. A newer version number is refused with `BriefError::Version`.
- N-1 rule: a change that adds a field bumps the version; the new reader accepts the old file by defaulting the
  field, and the old reader refuses the new file by version.

## Cassette (`*.jsonl`)

- Line 1 is the header `{"format":"sarathi.cassette","version":1,"model":...,"recorded_on":"YYYY-MM-DD"}`; further lines
  are entries with a `seq` that must count up from 0, a request (or its hash) and the recorded response (a complete
  body or frames with optional `offset_ms`). Written version: `CASSETTE_VERSION`.
- Unknown fields are refused everywhere; a wrong `format` or a `version` of 0 or above the reader's is refused.
- N-1 rule as above. Replay compares the request's JSON and its bytes; equal JSON with different bytes is a mismatch.
- Recording refuses to write text that looks like a secret.

## Run record (`<root>/<date>/<purpose>/<arm>/<brief>/<run>.json`)

- One pretty-printed JSON object per run: `brief`, `arm` (unique name, e.g. `new.strong`), `slot` (the slot the arm
  filled), `model` (the concrete id; the price key), `run`, `accepted`, `valid_ops`, `total_ops`, `usage`, `steps`,
  `wall_ms`, `error`.
- **Versioned from the start of this change:** `version` (1, `RUN_RECORD_VERSION`) and `purpose` (`tune` | `measure`) are required fields; the path is `<root>/<date>/<purpose>/<arm>/<brief>/<run>.json`. Unknown fields are still ignored, so the next field change bumps `version`. `slot` is `#[serde(default)]` (empty when absent). A tuning pass and the measurement never share a directory, `arm_stats` refuses a mix of purposes, and the kill line fails on stats that are not from a measurement pass.
- Components of the path (`date`, `arm`, `brief`) are checked to be plain names before anything is written.
- A pass that spends money saves each record as its run ends (`save_record`): written and synced to
  `<run>.json.tmp`, then renamed, and never over an existing record. One writer per run directory.
- `read_records` reads a whole pass back (version N and N-1) and skips nothing, because a skipped record is spend that
  goes uncounted: a file that is not a whole record (a left-over `.tmp` included), an unknown version or a record that
  is not at its own path is an error naming the file.
- The directory is synced after the rename. To recover a left-over `<run>.json.tmp`, first make sure no pass is running
  (`<root>/lock` is free: a save in progress has a `.tmp` too). Then, if it holds a whole record, rename it to
  `<run>.json`; if it is cut off, delete it.

## Pass directory (`<root>/<pass>/<date>/`)

- One root holds every pass of a measurement: `<pass>` is `smoke`, `measure` or `tune-<round>` (rounds from 1). Under a
  pass is one date (a stopped pass is resumed under it), holding the run records (`tune/` or `measure/`, as above) and
  `report.md` and `report.json`. `<root>/lock` is locked while a pass runs.
- Both reports carry a row per arm and brief category (`categories` in `report.json`: `arm`, `category`, `briefs`,
  `runs`, `accepted`, `accept_rate`, `pass_all_rate`). The category is the brief id up to its last `-` (`adv-03` is
  `adv`, `no-change-01` is `no-change`), so a brief set names its categories through its ids.
- Every record under the root counts towards the slot caps. Anything else under the root, and a record on a slot the
  configuration lacks, is an error.

## Proposal (the artifact the structural check reads)

- One JSON object: `proposal` (2, `PROPOSAL_VERSION`), `errors`, `required_sections`, `sections`, `contrast`
  (`pair`, `ratio`), and from version 2 an optional `no_change_reason` (the run's final answer when it issued no
  operation and finished, not cut off by a step or budget cap). Version 1 still reads, without `no_change_reason`; unknown fields and any other version are refused, and a refused artifact is a run
  not accepted.
- Accepted: at least one valid operation (or, on a brief with `no_change_ok`, no operation issued at all and a
  non-blank `no_change_reason`; the other rules then apply to the unchanged site), no error, at least one required section and none missing, at least one
  contrast pair and every ratio from the minimum (4.5) to 21. It is stored in no run record.

