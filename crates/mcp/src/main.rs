mod api;
mod catalog;

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Result;
use clap::Parser;
use serde_json::{Map, Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{Mutex, mpsc},
};

use crate::{
    api::{Api, Settings},
    catalog::{Catalog, Filter},
};

const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Ledgerscope: EVM and Tron transaction analysis. Tools mirror the Ledgerscope HTTP API one to one.
Typical flow: chains to see served chains; graph or graph_taint to build a graph around roots; graph_low_level to see stored raw transactions as the chain recorded them, with the source of every transfer; addresses lookup and labels to see what is known; label_sources to pull provider labels; entities, clusters and attributions to record who is behind addresses; identity claims for structured facts.
Every label, attribution and fact is stored with provenance taken from the api key (create the key with source_kind agent), so say what heuristic or evidence led to a mark in its note.
Pass canvas_id to read and write inside a canvas scope. A 409 from graph tools means part of the span is not indexed: resend with confirm_rpc only if the user accepts live RPC calls.
Answers over the output limit are saved in full to a file under .ledgerscope/responses; the reply gives its path and the JSON shape, so read that file instead of retrying the same call.";

#[derive(Parser, Debug)]
#[command(about = "MCP server over stdio for the Ledgerscope API")]
struct Args {
    #[arg(
        long,
        env = "LEDGERSCOPE_API_URL",
        default_value = "http://127.0.0.1:3000"
    )]
    api_url: String,
    #[arg(long, env = "LEDGERSCOPE_API_KEY", hide_env_values = true)]
    api_key: Option<String>,
    #[arg(
        long,
        env = "LEDGERSCOPE_API_KEY_FILE",
        default_value = ".ledgerscope/agent.key"
    )]
    api_key_file: PathBuf,
    #[arg(
        long,
        env = "LEDGERSCOPE_MCP_SPEC_CACHE",
        default_value = ".ledgerscope/openapi.json"
    )]
    spec_cache: PathBuf,
    #[arg(long, env = "LEDGERSCOPE_CANVAS_ID")]
    canvas_id: Option<String>,
    #[arg(long, env = "LEDGERSCOPE_MCP_READ_ONLY", default_value_t = false)]
    read_only: bool,
    #[arg(long, env = "LEDGERSCOPE_MCP_TAGS", value_delimiter = ',')]
    tags: Vec<String>,
    #[arg(long, env = "LEDGERSCOPE_MCP_TIMEOUT_SECS", default_value_t = 300)]
    timeout_secs: u64,
    #[arg(
        long,
        env = "LEDGERSCOPE_MCP_MAX_OUTPUT_BYTES",
        default_value_t = 200_000
    )]
    max_output_bytes: usize,
    #[arg(
        long,
        env = "LEDGERSCOPE_MCP_SPILL_DIR",
        default_value = ".ledgerscope/responses"
    )]
    spill_dir: PathBuf,
}

struct Server {
    api: Api,
    filter: Filter,
    catalog: Mutex<Option<Arc<Catalog>>>,
}

impl Server {
    async fn catalog(&self) -> Result<Arc<Catalog>> {
        let mut slot = self.catalog.lock().await;
        if let Some(catalog) = slot.as_ref() {
            return Ok(catalog.clone());
        }
        let spec = self.api.spec().await?;
        let catalog = Arc::new(Catalog::from_spec(&spec, &self.filter));
        eprintln!("ledgerscope-mcp: {} tools", catalog.tools.len());
        *slot = Some(catalog.clone());
        Ok(catalog)
    }

    async fn handle(&self, message: Value) -> Option<Value> {
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let id = id?;
        let result = match method {
            "initialize" => Ok(initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => self.list().await,
            "tools/call" => Ok(self.call(&params).await),
            _ => Err((-32601, format!("method {method} is not supported"))),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        })
    }

    async fn list(&self) -> Result<Value, (i64, String)> {
        let catalog = self
            .catalog()
            .await
            .map_err(|error| (-32603, format!("{error:#}")))?;
        Ok(json!({ "tools": catalog.tools.iter().map(|tool| tool.listing()).collect::<Vec<_>>() }))
    }

    async fn call(&self, params: &Value) -> Value {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let empty = Map::new();
        let arguments = params
            .get("arguments")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let outcome = match self.catalog().await {
            Err(error) => Err(error),
            Ok(catalog) => match catalog.get(name) {
                None => Err(anyhow::anyhow!("unknown tool {name}")),
                Some(tool) => self.api.call(tool, arguments).await,
            },
        };
        let (text, is_error) = match outcome {
            Ok(outcome) => (outcome.text, outcome.is_error),
            Err(error) => (format!("{error:#}"), true),
        };
        json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
    }
}

fn initialize(params: &Value) -> Value {
    let asked = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("");
    let version = PROTOCOL_VERSIONS
        .iter()
        .find(|version| **version == asked)
        .unwrap_or(&PROTOCOL_VERSIONS[1]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "ledgerscope", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let tags: HashSet<String> = args
        .tags
        .iter()
        .map(|tag| tag.trim().to_owned())
        .filter(|tag| !tag.is_empty())
        .collect();
    let server = Arc::new(Server {
        api: Api::new(Settings {
            base: args.api_url,
            key: args.api_key,
            key_file: Some(args.api_key_file),
            spec_cache: Some(args.spec_cache),
            canvas: args.canvas_id,
            timeout: Duration::from_secs(args.timeout_secs),
            max_output_bytes: args.max_output_bytes,
            spill_dir: Some(args.spill_dir),
        })?,
        filter: Filter {
            read_only: args.read_only,
            tags: (!tags.is_empty()).then_some(tags),
        },
        catalog: Mutex::new(None),
    });

    let (sender, mut receiver) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(message) = receiver.recv().await {
            let mut line = message.to_string();
            line.push('\n');
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(error) => {
                let _ = sender.send(json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("parse error: {error}") },
                }));
                continue;
            }
        };
        let server = server.clone();
        let sender = sender.clone();
        tokio::spawn(async move {
            if let Some(reply) = server.handle(message).await {
                let _ = sender.send(reply);
            }
        });
    }
    drop(sender);
    let _ = writer.await;
    Ok(())
}
