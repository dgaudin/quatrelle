// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The JSON-RPC Quatrelle's MCP server reads on stdin, and the control line its window serves on
//! the loopback port: lines within the byte cap, envelopes within the limits, batches within
//! their count. Hostile bytes get an error reply, never a crash and never an unbounded
//! allocation.

#![no_main]

use libfuzzer_sys::fuzz_target;

use serde_json::Value;

use craft_jsonrpc::{Limits, control, read_line, parse_json, process};
use craft_mcp_server::{Incoming, Info, Server, Tools, read_message};

/// Quatrelle's `Info::max_line` (apps/quatrelle-cli/src/mcp.rs).
const MAX_LINE: usize = 4 << 20;

struct Sink;

impl Tools for Sink {
    fn instructions(&self) -> String {
        String::new()
    }
    fn list(&mut self) -> Vec<Value> {
        Vec::new()
    }
    fn call(&mut self, _name: &str, _args: &Value) -> Value {
        Value::Null
    }
}

fuzz_target!(|data: &[u8]| {
    let limits = Limits::default();
    // stdin: each line read with the cap, parsed with the limits, dispatched.
    let mut input = std::io::Cursor::new(data);
    while let Ok(Some(line)) = read_line(&mut input, MAX_LINE) {
        if let Ok(value) = parse_json(&line, limits) {
            let _ = process(
                &value,
                limits,
                |req| {
                    let _ = req.method;
                    Ok(Value::Null)
                },
                |_| {},
            );
        }
    }
    // The window's control port: one bounded control line at a time.
    if let Ok(text) = std::str::from_utf8(data) {
        for line in text.lines() {
            let _ = control::process_line(line, MAX_LINE, |method, params| {
                let _ = (method, params);
                Ok::<Value, String>(Value::Null)
            });
        }
    }
    // The MCP server's own reader, then a whole server over what it read.
    let mut input = std::io::Cursor::new(data);
    let mut server = Server::new(Info { name: "quatrelle", title: "Quatrelle", version: "0", max_line: MAX_LINE }, Sink);
    while let Ok(Some(incoming)) = read_message(&mut input, MAX_LINE) {
        match incoming {
            Incoming::Line(line) => {
                let _ = server.handle_line(&line);
            }
            Incoming::Refused(_) => {}
        }
    }
});
