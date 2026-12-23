//! A call as an agent makes it (`callTool` of src/tools.js), and a stand-in MCP server in sh.

#![allow(dead_code)]

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::Env;
use ksp_base::broker::Answer;
use serde_json::Value;

/// A call of a tool, as `ksproxy mcp` makes it.
pub async fn call(env: &Env, name: &str, args: Value) -> Answer {
    let kinds = ksp_kinds::all();
    let stderr = |_: &str| {};
    let context = CallContext::new(
        &kinds,
        &ksp_wire::broker::Link,
        env,
        &stderr,
        &ksp_wire::listen_status::key_file,
    );
    call_tool(name, &args, &context).await
}

/// An MCP server with the one tool `get_issue`, which answers `done`.
pub const MCP: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  [ -n "$id" ] || continue
  case "$line" in
    *'"method":"initialize"'*) r='"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"stand-in","version":"1.0.0"}}' ;;
    *'"method":"tools/list"'*) r='"result":{"tools":[{"name":"get_issue","description":"x","inputSchema":{"type":"object"}}]}' ;;
    *'"method":"tools/call"'*) r='"result":{"content":[{"type":"text","text":"done"}]}' ;;
    *'"method":"ping"'*) r='"result":{}' ;;
    *) r='"error":{"code":-32601,"message":"Method not found"}' ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,%s}\n' "$id" "$r"
done
"#;
