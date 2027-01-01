```
name: vs-tdd
description: "Testing policy of this repository: risk tiers, test matrix, Red and Green commits, stress runs, final checks and the G8 evidence block. Use when writing a spec, implementing a change, preparing a pull request or reviewing it at gate G8."
config:
  scope: workspace
  tags:
    - tdd
    - testing
    - review
```

## Purpose

Define once how a change is tested and proven. `vs-architect` sets the risk tier and the test matrix in the spec, `vs-coder` follows them, and G8 checks the evidence.

### Risk tiers

| Tier | Typical work | Cycle |
|---|---|---|
| T0 | Docs, character data, profile text, refactor without behaviour change | Tests and code together, no Red commit. Add a test first if refactored behaviour has none. Docs need no tests. |
| T1 | Features, every bug fix, prompts and LLM parsing, providers, FFmpeg filters, uploads, queries | All matrix tests first (Red), then Green per group. |
| T1-C | Critical invariants: claiming and retrying jobs, agent pools, provider keys and concurrency, startup recovery, duplicate uploads | As T1, but each invariant has its own Red and Green commit, and the final checks include the stress run. |
| T2 | New pipeline stage, incompatible payload, queue or schema redesign | As T1-C, and the architect also reruns the stress run at G8. |

Only `vs-architect` sets or changes a tier. A spec that changes behaviour and has no tier or matrix goes back to `vs-architect`.

### Test matrix

One row per scenario: happy path, edge, invalid input, failure and retry.

| ID | Group | Given / When / Then | Test name | Level | Invariant |
|---|---|---|---|---|---|
| S1 | claim | 20 pending jobs / 30 concurrent claims / every job is claimed once | `postgres_concurrent_claims_are_distinct` | stress | yes |

Levels:

- **Unit**: `#[test]` or `#[tokio::test]` in the `tests` module of the file, run by `cargo test`.
- **Integration**: needs PostgreSQL or FFmpeg. Database tests use `db::test_support::TestDb`, are marked `#[ignore = "needs TEST_DATABASE_URL"]` and have `postgres` in the name. The render test has `renders` in the name and is ignored too.
- **Stress**: many concurrent operations in one test, run 20 times.

### Invariants to preserve

- **Ownership**: a job is claimed by one worker only; a production has one output folder; one studio per database.
- **Ordering**: stages hand off in order through `db.handoff_job`; shots are numbered 1..n; migrations run in number order.
- **Synchronization**: the Builder and the Renderer use the same overlap, `Transition::fade_between`; concurrency limits of pools and providers hold.
- **Persistence**: queued payloads still decode; files are written through `.part` and renamed; a retried job is safe to run again; applied migrations never change.

## Steps

1. **Red** (T1 and above): write the matrix tests and the minimum stubs to compile. Run them with a narrow filter. Each must fail for its expected reason; a compile error or a missing database is not Red. Commit as `test(<scope>): <feature> [red]` and keep one failure line per test.
2. **Green**: implement one group, run its tests and those of the touched modules, commit as `feat` or `fix`. Repeat for each group.
3. **Refactor** if useful, with unchanged tests that stay green.
4. **Final checks**, once at the end and again after a rebase:
   - always: `cargo check`, `cargo clippy` (no new warnings) and `cargo test`;
   - changes to `src/db.rs`, `src/models/`, `src/oauth.rs` or `migrations/`: `TEST_DATABASE_URL=... cargo test postgres -- --ignored`;
   - changes to the Renderer, `Motion` or `Transition`: `cargo test renders -- --ignored`;
   - T1-C and T2: the stress run, 20 of 20 passes. Drop `--ignored` for a test that is not ignored:

```bash
for i in $(seq 20); do cargo test <filter> -q -- --ignored || break; done
```

5. **Self-check**: every matrix row maps to a passing test that fails when the behaviour breaks; no assertion that cannot fail; no test was deleted, ignored or weakened.
6. **Evidence**: put this block in the pull request, with real output only.

```
## G8 evidence
Risk: <tier>
Red: <sha> `<command>` -> <one failure line per test> | n/a (T0)
Green: <group or invariant> <sha>, ...
Matrix: S1 -> <test>, S2 -> <test>, ...
Acceptance criteria: 1 -> <evidence>, 2 -> <evidence>, ...
Checks: <command> -> <result>, ...
Stress: 20/20 | n/a
Not verified: <what and why> | none
```

## Rules

- Never claim a result you did not see. A check that could not run is "not run: <reason>", never a pass.
- Never delete, ignore or weaken a test, or change an expected value, unless the spec changed that requirement.
- Never squash a Red commit into the fix.
- Tests use no paid API, upload, network service or fixed order. Test providers with fake clients.
- Database tests use `TEST_DATABASE_URL` only, never `DATABASE_URL`.
- A test that both passes and fails on the same commit is a defect: report it, do not rerun until green.
- Quote only the relevant lines of cargo output.
