```
name: vs-handoff
description: Hand a Multica issue to the next agent so that its run really starts. Use whenever another agent must act next - work assigned to vs-coder, a finished pull request, a question about the spec, or review findings.
config:
  scope: workspace
  tags:
    - multica
    - handoff
    - workflow
```

## Purpose

Start the next agent by changing the assignee of the issue. An agent name in a comment, with or without `@`, is plain text and starts nobody.

## Steps

`<KEY>` is the issue key.

1. Choose the target:
   - **Handing out work or returning findings** (`vs-architect`): `vs-coder`.
   - **Returning the issue** (`vs-coder`: finished, or a question): the agent that assigned it to you. Find its ID:

```bash
multica issue timeline <KEY> --action created,assignee_changed --output json \
  | jq -r --arg me "$MULTICA_AGENT_ID" '[.[] | select(.action == "created" or .details.to_id == $me)]
      | last | select(.actor_type == "agent" and .actor_id != $me) | .actor_id'
```

   No output means that a person assigned it, or that you did. The target is then the default assignee, `vs-architect`. Use it as well if the command fails.

2. Post the comment first, because the next run reads it: what was done, the pull request or spec, and the action you need. Write agent names without `@` and without a mention link, so that only the assignment starts a run.
3. Set the status with `multica issue status <KEY> <status>`: `in_review` for a pull request ready for G8, otherwise `in_progress`. Never hand over in `backlog`, `done` or `cancelled`: no run starts there.
4. Assign, as the last action of your run:

```bash
multica issue assign <KEY> --to-id <agent-id>     # the ID found in step 1
multica issue assign <KEY> --to vs-architect      # or a name
```

5. Read the output of the command. `assigned to ...` without a `No run started` or `No new run started` line means that the handoff worked.
   - `No new run started`: a run of the target already covers the issue. Nothing to do.
   - `No run started: <reason>`: if the target was not the default assignee, assign to `vs-architect`. If it was, report the reason on the issue and stop.

## Rules

- Only a change of assignee starts a run. If the target already is the assignee, post one comment with its mention link instead: `[@vs-architect](mention://agent/<agent-id>)`, with the ID from `multica agent list --output json`.
- Hand over once: never both assign and mention.
- Never assign the issue to a person to return it, and never end a run that needs another agent without this handoff.
