# Examples

- `stdio-client.json`: an MCP client entry that starts `editant-server` over stdio on one vault. Replace
  `/path/to/vault`; add `"--read-only", "1"` to the args to serve it without write tools.

Anything else (HTTP transport, bearer token, systemd) is in [`deploy/`](../deploy/README.md). These examples are
configuration, not code, and are not tested.
