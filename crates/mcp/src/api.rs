use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use reqwest::{Client, StatusCode, header};
use serde_json::{Map, Value};

use crate::catalog::{BODY_ARG, CANVAS_ARG, Tool};

pub struct Api {
    client: Client,
    base: String,
    key: Option<String>,
    key_file: Option<PathBuf>,
    spec_cache: Option<PathBuf>,
    canvas: Option<String>,
    max_output_bytes: usize,
    spill_dir: Option<PathBuf>,
}

pub struct Settings {
    pub base: String,
    pub key: Option<String>,
    pub key_file: Option<PathBuf>,
    pub spec_cache: Option<PathBuf>,
    pub canvas: Option<String>,
    pub timeout: Duration,
    pub max_output_bytes: usize,
    pub spill_dir: Option<PathBuf>,
}

pub struct Outcome {
    pub text: String,
    pub is_error: bool,
}

impl Api {
    pub fn new(settings: Settings) -> Result<Self> {
        let client = Client::builder()
            .timeout(settings.timeout)
            .user_agent(concat!("ledgerscope-mcp/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("failed to build the http client")?;
        Ok(Self {
            client,
            base: settings.base.trim_end_matches('/').to_owned(),
            key: settings.key.filter(|key| !key.trim().is_empty()),
            key_file: settings
                .key_file
                .filter(|path| !path.as_os_str().is_empty()),
            spec_cache: settings
                .spec_cache
                .filter(|path| !path.as_os_str().is_empty()),
            canvas: settings.canvas.filter(|canvas| !canvas.trim().is_empty()),
            max_output_bytes: settings.max_output_bytes,
            spill_dir: settings
                .spill_dir
                .filter(|path| !path.as_os_str().is_empty()),
        })
    }

    fn key(&self) -> Option<String> {
        if let Some(key) = &self.key {
            return Some(key.trim().to_owned());
        }
        let path = self.key_file.as_ref()?;
        std::fs::read_to_string(path)
            .ok()
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty())
    }

    pub async fn spec(&self) -> Result<Value> {
        match self.live_spec().await {
            Ok(spec) => {
                if let Some(cache) = &self.spec_cache
                    && let Err(error) = store(cache, &spec)
                {
                    eprintln!("ledgerscope-mcp: openapi cache not written: {error:#}");
                }
                Ok(spec)
            }
            Err(error) => {
                let cache = self
                    .spec_cache
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("{error:#}"))?;
                let raw = std::fs::read_to_string(cache).map_err(|_| {
                    anyhow::anyhow!(
                        "{error:#}; start the api once so {} gets cached",
                        cache.display()
                    )
                })?;
                eprintln!(
                    "ledgerscope-mcp: api unreachable, tools come from {}",
                    cache.display()
                );
                serde_json::from_str(&raw)
                    .with_context(|| format!("{} is not json", cache.display()))
            }
        }
    }

    async fn live_spec(&self) -> Result<Value> {
        let url = format!("{}/openapi.json", self.base);
        let response = self
            .client
            .get(&url)
            .send()
            .await
            .with_context(|| format!("cannot reach the ledgerscope api at {}", self.base))?;
        let status = response.status();
        if !status.is_success() {
            bail!("{url} answered {status}");
        }
        response.json().await.context("openapi.json is not json")
    }

    pub async fn call(&self, tool: &Tool, arguments: &Map<String, Value>) -> Result<Outcome> {
        let mut path = tool.path.clone();
        for name in &tool.path_params {
            let value = arguments
                .get(name)
                .and_then(scalar)
                .with_context(|| format!("missing path parameter {name}"))?;
            path = path.replace(&format!("{{{name}}}"), &encode_segment(&value));
        }
        let mut query = Vec::new();
        for name in &tool.query_params {
            match arguments.get(name) {
                None | Some(Value::Null) => {}
                Some(Value::Array(items)) => {
                    query.extend(items.iter().filter_map(scalar).map(|v| (name.clone(), v)))
                }
                Some(value) => {
                    if let Some(value) = scalar(value) {
                        query.push((name.clone(), value));
                    }
                }
            }
        }
        let mut request = self
            .client
            .request(tool.method.clone(), format!("{}{path}", self.base))
            .header(header::ACCEPT, "application/json");
        if !query.is_empty() {
            request = request.query(&query);
        }
        if let Some(key) = self.key() {
            request = request.bearer_auth(key);
        }
        let canvas = arguments
            .get(CANVAS_ARG)
            .and_then(Value::as_str)
            .filter(|canvas| !canvas.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| self.canvas.clone());
        if let Some(canvas) = canvas {
            request = request.header("x-canvas-id", canvas);
        }
        if tool.has_body {
            match arguments.get(BODY_ARG) {
                Some(body) if !body.is_null() => request = request.json(body),
                _ if tool.body_required => bail!("this tool needs a body argument"),
                _ => {}
            }
        }

        let response = request
            .send()
            .await
            .context("the ledgerscope api did not answer")?;
        let status = response.status();
        let raw = response
            .text()
            .await
            .context("the response body did not arrive")?;
        let parsed = serde_json::from_str::<Value>(&raw).ok();
        let body = match &parsed {
            Some(json) => json.to_string(),
            None => raw,
        };
        let text = if status == StatusCode::NO_CONTENT || body.is_empty() {
            format!("HTTP {status}")
        } else if status.is_success() {
            body
        } else {
            format!("HTTP {status}: {body}")
        };
        Ok(Outcome {
            text: self.cap(&tool.name, text, parsed.as_ref()),
            is_error: !status.is_success(),
        })
    }

    fn cap(&self, tool: &str, text: String, json: Option<&Value>) -> String {
        if text.len() <= self.max_output_bytes {
            return text;
        }
        if let Some(dir) = &self.spill_dir {
            match spill(dir, tool, &text, json.is_some()) {
                Ok(path) => {
                    let mut notice = format!(
                        "The answer is {} bytes, over the {} byte limit, so it was saved in full to {}\nRead or query that file (jq, python) instead of calling again.",
                        text.len(),
                        self.max_output_bytes,
                        path.display()
                    );
                    if let Some(json) = json {
                        notice.push_str("\nShape:\n");
                        outline(json, 0, "", &mut notice);
                    }
                    return notice;
                }
                Err(error) => {
                    eprintln!("ledgerscope-mcp: large answer not saved: {error:#}");
                }
            }
        }
        let mut end = self.max_output_bytes;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        format!(
            "{}\n…[truncated: {} of {} bytes shown; narrow the request (smaller span, fewer roots, limits) to see the rest]",
            &text[..end],
            end,
            text.len()
        )
    }
}

fn spill(dir: &Path, tool: &str, text: &str, is_json: bool) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let name: String = tool
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let extension = if is_json { "json" } else { "txt" };
    let path = dir.join(format!("{name}-{stamp}.{extension}"));
    std::fs::write(&path, text).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(std::fs::canonicalize(&path).unwrap_or(path))
}

const OUTLINE_DEPTH: usize = 4;
const OUTLINE_KEYS: usize = 40;

fn outline(value: &Value, depth: usize, label: &str, out: &mut String) {
    let indent = "  ".repeat(depth);
    let head = if label.is_empty() {
        indent
    } else {
        format!("{indent}{label}: ")
    };
    match value {
        Value::Object(map) => {
            out.push_str(&format!("{head}object ({} keys)\n", map.len()));
            if depth < OUTLINE_DEPTH {
                for (key, child) in map.iter().take(OUTLINE_KEYS) {
                    outline(child, depth + 1, key, out);
                }
            }
        }
        Value::Array(items) => {
            out.push_str(&format!("{head}array ({} items)\n", items.len()));
            if depth < OUTLINE_DEPTH
                && let Some(first) = items.first()
            {
                outline(first, depth + 1, "[0]", out);
            }
        }
        Value::String(text) => {
            let short: String = text.chars().take(60).collect();
            out.push_str(&format!("{head}string {short:?}\n"));
        }
        other => out.push_str(&format!("{head}{other}\n")),
    }
}

fn store(path: &Path, spec: &Value) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let staging = path.with_extension("tmp");
    std::fs::write(&staging, spec.to_string())?;
    std::fs::rename(&staging, path)?;
    Ok(())
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

fn encode_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'~' | b':') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_path_segments() {
        assert_eq!(encode_segment("0xAb/../x y"), "0xAb%2F%2E%2E%2Fx%20y");
    }

    #[test]
    fn large_answers_are_saved_whole() {
        let dir = std::env::temp_dir().join(format!("ledgerscope-mcp-test-{}", std::process::id()));
        let api = Api::new(Settings {
            base: "http://127.0.0.1:1".into(),
            key: None,
            key_file: None,
            spec_cache: None,
            canvas: None,
            timeout: Duration::from_secs(1),
            max_output_bytes: 64,
            spill_dir: Some(dir.clone()),
        })
        .unwrap();
        let json = serde_json::json!({ "graph": { "edges": vec![1; 100] } });
        let text = json.to_string();
        let notice = api.cap("canvases_canvas", text.clone(), Some(&json));
        assert!(notice.contains("edges: array (100 items)"));
        let saved = std::fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
