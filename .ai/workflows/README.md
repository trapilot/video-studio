# n8n workflows of this workspace

The `ai-automation-stack` imports the workflows in this folder into n8n, one independent copy per workspace that
has this repository.

## Files

- `*.json` (except `config.json`): an n8n workflow export. Keep its `id`, so that a new import replaces the workflow
  instead of adding one. Set `"active": true` to publish it. No secrets in these files.
- `config.json` (optional): makes a workflow callable with `/flow` from chat, keyed by file name without `.json`:

  ```json
  { "workflows": { "my-flow": { "chat": { "input": "topic", "usage": "<topic>" } } } }
  ```

  Such a workflow needs `"active": true` and one POST Webhook node with the `Hub Call` header credential. Call it as
  `/flow <workspace>.my-flow <text>`.

## Placeholders

Strings may contain `__WORKSPACE__` (the workspace name) and `__REPO_DIR__` (the absolute path of the main clone).

## Import

`ws_setup.sh`, `hub-workspace init <workspace>` and `hub-workspace start <workspace>` (without a repo) import the
workflows from the main clone, so a change must be merged and pulled first. Not from chat or from a Multica run. Each
copy gets its own id, webhook path (`<workspace>-<path>`) and the name `[<workspace>] <name>`.

Editing a workflow in the n8n UI is overwritten the next time its file changes. Removing a file removes its workflow.
Credentials are the shared ones of the stack, or ones made in the n8n UI.

`daily-status.json` is an example: it sends the status of the repositories to the notification channels at 09:00. It
ships with `"active": false`.
