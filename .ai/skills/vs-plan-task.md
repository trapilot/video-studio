```
name: vs-plan-task
description: Turn a request into a spec that vs-coder can implement without design decisions, then split and assign the work. Use for every new task that may change the repository.
config:
  scope: workspace
  tags:
    - planning
    - spec
    - workflow
```

## Purpose

Turn a request into a spec that `vs-coder` can implement without making design decisions, and split and assign the work.

## Steps

1. Classify the request: question, feature, bug, refactor or investigation. A question or investigation that needs no code change is answered directly.
2. Find the affected files and contracts.
3. Check for other work in progress on the same files (`hub-workspace waits <ws>` lists the open pull requests; also check other open issues).
4. Decide the design.
5. Write the spec to `docs/prd/YYYY-MM-DD-<short-slug>.md` and put its path on the task. It contains:
   - goal and background (for a bug: root cause and evidence);
   - scope and non-goals;
   - design;
   - exact files and functions;
   - contracts and invariants: payload compatibility and `APP_VERSION`, idempotent assets, the timing shared by Builder and Renderer;
   - edge cases and risks;
   - risk tier and test matrix (see `vs-tdd`);
   - acceptance criteria, each with a test or check;
   - verification commands.
6. Split only when the parts are independent, otherwise keep one task.
7. Assign to `vs-coder` as your agent instructions say ("Assign the work"), as the last action of the run; the message names the spec and the task folder.

## Rules

- Leave no open decision to the coder, and list assumptions explicitly.
- Ask the user only for decisions that cost money, publish something, delete data or change what the product does.
- Write specs in English and task comments in the user's language.
- Parts that share files run one after another.
