# PRD: `.ai/` holds two coding agents, architect and coder

Supersedes the agent table of Part B in `2027-01-01-postgres-and-ai-folder.md`.

## Revision: old skills removed

On the user's decision, the ten existing skills are deleted because they describe the pipeline and are not needed now. Only `vs-plan-task` remains, used by `vs-architect`; `vs-coder` has no skill. Both agents rely on `CLAUDE.md` and `AGENTS.md` for conventions, contracts and checks. Where the text below keeps, rewords or lists those ten skills, or moves rules into them, this section wins.

## Revision: hub commands, G8 and merging

On the user's request, `vs-architect` also owns the task workspaces (`hub-workspace`, `hub-graph`), the G8 review of pull requests and merging through `hub-workspace merge` once G8 passed. This replaces the rule below that merging needs the user's OK. `vs-coder` works in the prepared task folder and delivers a pull request with the G8 evidence. `.gitignore` excludes the graph folders.

## Revision: TDD standard of the coder

On the user's request, `vs-coder` works by risk tier and test matrix and delivers complete G8 evidence. A new skill, `vs-tdd`, used by both agents, defines the tiers, the matrix, the invariants, the final checks and the evidence block. `vs-architect` sets tier and matrix in the spec. Statements that `vs-coder` has no skill or that only `vs-plan-task` exists are replaced by this.

## Goal and background

`.ai/agents` and `.ai/skills` are imported into Multica. They describe the agents that **develop this repository** (plan, code, debug, refactor) and the skills those agents use. They are not the runtime pipeline agents (Planner, Writer, Builder, ...), which are Rust code in `src/agents/`.

The current five agents (`vs-content`, `vs-engine`, `vs-media`, `vs-publishing`, `vs-reviewer`) mirror the pipeline stages, which mixes the two meanings up. None of them splits and assigns work, and none is the default assignee.

## Scope

- Replace the five agents by `vs-architect` (default assignee) and `vs-coder`.
- Add one skill, `vs-plan-task`. Keep the ten existing skills.
- Make the wording of skills and docs separate "coding agent" from "pipeline agent".

## Non-goals

- No Rust, schema, profile or behaviour change. Do not touch `src/`, `migrations/`, `data/` or `templates/`.
- No third agent. The request says "3 agents" but names and describes two; investigation and review belong to the architect.
- No change to other repositories or to Multica itself.
- No commit.

## Design

### Roles

| | `vs-architect` | `vs-coder` |
|---|---|---|
| Role | Tech lead and expert in the software side of automated video production | Rust engineer |
| Does | Receives every new task, investigates, designs, writes the spec, splits and assigns work, reviews the result | Implements the approved spec: code, debug, refactor, tests |
| Never | Edits production code | Changes scope or design, or starts without a spec |
| `runtime-config.role` / `avatar` | `tech-lead` / `architect` | `worker` / `coder` |
| `model` / `thinking-level` | `claude-opus-5-5` / `high` | `claude-sonnet-5-5` / `medium` |
| `default-assignee` | `true` | `false` |
| Skills | `vs-plan-task`, all other skills | all skills except `vs-plan-task` |

Flow: new task -> `vs-architect` (spec) -> `vs-coder` (implementation and evidence) -> `vs-architect` (review) -> done, or back to `vs-coder` with findings.

The architect gets the `vs-change-*` and `vs-add-*` skills because they hold each area's contracts, which a spec and a review need.

### `vs-architect` content

- **Responsibilities**: first receiver of every task; owns architecture, contracts between stages (payloads), provider choice, schema and the spec; splits and assigns work; reviews. Domain expertise, stated concretely: FFmpeg filter graphs (`zoompan`, `xfade`, `acrossfade`), codecs and pixel formats, 9:16 short-form video, audio/subtitle sync (WAV, ASS), speech synthesis and image generation providers, LLM scripting with lenient parsing, job queues with retry and idempotency, API quota and cost, YouTube upload and OAuth.
- **Workflow**:
  1. Read the task, `AGENTS.md`, `CLAUDE.md`, and the skill of each affected area.
  2. Investigate in the code. For a bug, prove the root cause with `file:line` evidence before designing a fix; use `vs-debug-production` for a stuck or failed run.
  3. Write the spec with `vs-plan-task`.
  4. Assign it to `vs-coder`. A question that needs no code change is answered directly, without a handoff.
  5. Review the delivered diff against the spec and run `vs-verify-change` itself rather than trusting the report. Report findings most severe first, with file, line and a failure scenario. Return them to `vs-coder`, or accept.
- **Restrictions**: never edit production code, tests, schema or character data (spec and planning documents only); never hand over a spec with an open design decision; never run two coding tasks that touch the same files at once; do not merge or push to `main` without the user's OK; the paid/public rule below.

### `vs-coder` content

- **Responsibilities**: implement, debug and refactor anywhere in the repository as the spec says; write tests; deliver evidence.
- **Workflow**:
  1. Read the spec. Without one, or if it is ambiguous or contradicts the code, stop and hand the task back to `vs-architect` with the exact question.
  2. Load the skill of the area. List the mapping: Planner `vs-change-topics`; Writer and storyboard types `vs-change-storyboard`; Builder `vs-change-assets`; Renderer `vs-change-render`; Publisher, uploaders, OAuth `vs-change-upload`; `src/db.rs`, `src/models/`, `migrations/`, payloads `vs-change-database`; new video type `vs-add-profile`; new provider `vs-add-provider`; failed run `vs-debug-production`. For the scheduler, agent pools and Cleaner no skill exists: read `AGENTS.md` and the code.
  3. Implement by kind of work. Feature: smallest change that meets the acceptance criteria. Bug: first a test that reproduces it, then the fix. Refactor: no behaviour change, tests pass before and after, no mixed-in feature.
  4. Verify with `vs-verify-change`.
  5. Report to `vs-architect`: files changed, each acceptance criterion with its evidence, commands and results, what was not verified.
- **Restrictions**: no scope, design, schema or payload change outside the spec; no unrelated edits; never weaken a test; never merge its own work; the paid/public rule; shared code rules are in `vs-verify-change`.

Both agents state: do not `cargo run`, upload a video, run the OAuth flow or make a paid API call without the user's OK. Both say in the opening paragraph that they develop the code and are not a stage of the runtime pipeline.

### Engine rules to keep

`vs-engine` holds facts that no skill has. Move these to `.ai/skills/vs-change-database.md` or `.ai/skills/vs-verify-change.md` Rules (whichever fits; no duplicates):

- Two studios on one database are not supported: startup recovery requeues every `processing` job.
- Cleaner deletion never goes beyond `./output/<date>/<production_id>` (guard in `remove_intermediates`); cleanup is best effort and must not fail a published video.
- A new pipeline agent needs an `AgentType`, a payload struct, a registry entry in `Studio::new` and a handoff from the previous agent (`db.handoff_job`).

Also check the other deleted agents for rules that no skill states (for example: do not rename `Motion`/`Transition` values without updating the Writer prompt; `Gemini` serves both Planner and Writer) and keep them in the matching skill.

### `vs-plan-task` skill

Purpose: turn a request into a spec that `vs-coder` can implement without making design decisions, and split and assign the work.

Steps: classify (question, feature, bug, refactor, investigation); find affected files and contracts; check for other work in progress on the same files (`git status`, open branches and pull requests); decide the design; write `docs/prd/YYYY-MM-DD-<short-slug>.md` and put its path on the task; split only when the parts are independent, otherwise one task; assign to `vs-coder`.

Required spec sections: goal and background (root cause and evidence for a bug); scope and non-goals; design; exact files and functions; contracts and invariants (payload compatibility and `APP_VERSION`, idempotent assets, timing shared by Builder and Renderer); edge cases and risks; acceptance criteria, each with a test or check; verification commands.

Rules: no open decision left to the coder; list assumptions explicitly; ask the user only for decisions that cost money, publish something, delete data or change what the product does; specs are in English, task comments in the user's language; parts that share files run one after another.

### Wording

- Skill descriptions and Purpose lines that say "Work on the X agent" become "Change or debug the pipeline's X stage" (same file paths, same trigger sentence).
- `CLAUDE.md`: replace the `## Skills` section, whose list and `.claude/skills/` path no longer exist, by a section on `.ai/` (two agents, flow, the skills, and the distinction from `src/agents/`).
- `AGENTS.md`: add a short note near the overview with the same distinction. Nothing else changes there.
- `README.md`: line 268 points to `.ai/skills/vs-add-provider.md`; the project tree shows `.ai/agents/` and `.ai/skills/` instead of `.claude/skills/`.
- Do not edit the older PRD.

### Format

Follow `templates/AGENT.md` and `templates/SKILL.md` literally, like the existing files: metadata block fenced with triple backticks, same keys and order, same headings. Valid YAML; quote values that contain `: `. Keep `env`, `integrations`, `mcp-config`, `custom-args` and `max-concurrent-tasks` as in the current agents. File name equals `name`. Keep each agent file under about 90 lines.

## Acceptance criteria

1. `.ai/agents` contains exactly `vs-architect.md` and `vs-coder.md`; `.ai/skills` contains 11 files.
2. Every metadata block parses as YAML; exactly one agent has `default-assignee: true`, and it is `vs-architect`.
3. Every skill an agent lists exists, and every skill is used by at least one agent.
4. Outside `docs/prd/`, nothing mentions the five old agents or `.claude/skills`.
5. No technical fact of the existing skills or of the deleted agents' rules is lost.
6. `git status` shows changes only in `.ai/`, `docs/prd/`, `CLAUDE.md`, `AGENTS.md` and `README.md`.

## Risks

- The Multica import creates and updates agents. The old five may have to be archived by hand in Multica if they were already imported.

## Verification

```bash
git status --short
grep -rnE "vs-(content|engine|media|publishing|reviewer)|\.claude/skills" .ai README.md AGENTS.md CLAUDE.md   # no output
```

Plus a YAML parse of every metadata block and the cross-check of skill names. No Rust changes, so no cargo run is needed.

## Revision: handoff by assignment

- Problem: `vs-coder` finished and named `vs-architect` in a comment, but no run started. In Multica a name in a comment is plain text; a run starts from a `mention://agent/<id>` link or from a change of assignee.
- Change: new skill `vs-handoff`, used by both agents for every handoff. `vs-coder` returns the issue to the agent that assigned it (from `multica issue timeline`), or to the default assignee `vs-architect` if that was a person.
- Order: comment, status, then assign as the last action. The agent reads the output of the assign command to confirm that a run started.
- Check: the importer parses the skill, both agents list it, and the lookup returns the right target for an agent, a person, the agent itself and an issue created with an assignee.
