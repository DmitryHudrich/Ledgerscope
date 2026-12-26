use std::collections::{HashMap, HashSet};

use reqwest::Method;
use serde_json::{Map, Value, json};

const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
const MAX_REF_DEPTH: usize = 12;
const MAX_NAME_LEN: usize = 64;

const EXCLUDED_PREFIXES: [&str; 4] = ["/auth", "/api-keys", "/public/", "/scalar"];
const EXCLUDED_PATHS: [&str; 4] = ["/", "/openapi.json", "/monitor/stream", "/tls/observations"];
const READING_POSTS: [&str; 9] = [
    "/graph",
    "/graph/low-level",
    "/graph/taint",
    "/graph/entities",
    "/graph/entities/interplay",
    "/graph/entities/interplay/scan",
    "/risk/lookup",
    "/addresses/lookup",
    "/label-sources/labels",
];

pub const CANVAS_ARG: &str = "canvas_id";
pub const BODY_ARG: &str = "body";

#[derive(Clone, Debug)]
pub struct Tool {
    pub name: String,
    pub title: String,
    pub description: String,
    pub input_schema: Value,
    pub method: Method,
    pub path: String,
    pub path_params: Vec<String>,
    pub query_params: Vec<String>,
    pub has_body: bool,
    pub body_required: bool,
    pub read_only: bool,
    pub destructive: bool,
}

impl Tool {
    pub fn listing(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": {
                "title": self.title,
                "readOnlyHint": self.read_only,
                "destructiveHint": self.destructive,
                "idempotentHint": self.read_only || self.method == Method::DELETE || self.method == Method::PUT,
                "openWorldHint": false,
            },
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub read_only: bool,
    pub tags: Option<HashSet<String>>,
}

pub struct Catalog {
    pub tools: Vec<Tool>,
    by_name: HashMap<String, usize>,
}

impl Catalog {
    pub fn from_spec(spec: &Value, filter: &Filter) -> Self {
        let components = spec
            .pointer("/components/schemas")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut tools = Vec::new();
        let mut taken = HashSet::new();
        let Some(paths) = spec.get("paths").and_then(Value::as_object) else {
            return Self::new(tools);
        };
        for (path, item) in paths {
            if excluded(path) {
                continue;
            }
            for method in METHODS {
                let Some(operation) = item.get(method) else {
                    continue;
                };
                let Some(tool) = build(path, method, operation, &components, &mut taken) else {
                    continue;
                };
                if filter.read_only && !tool.read_only {
                    continue;
                }
                if let Some(tags) = &filter.tags {
                    let tag = tag_of(operation).unwrap_or_default();
                    if !tags.contains(&tag) {
                        continue;
                    }
                }
                tools.push(tool);
            }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        Self::new(tools)
    }

    fn new(tools: Vec<Tool>) -> Self {
        let by_name = tools
            .iter()
            .enumerate()
            .map(|(index, tool)| (tool.name.clone(), index))
            .collect();
        Self { tools, by_name }
    }

    pub fn get(&self, name: &str) -> Option<&Tool> {
        self.by_name
            .get(name)
            .and_then(|index| self.tools.get(*index))
    }
}

fn excluded(path: &str) -> bool {
    EXCLUDED_PATHS.contains(&path) || EXCLUDED_PREFIXES.iter().any(|p| path.starts_with(p))
}

fn tag_of(operation: &Value) -> Option<String> {
    operation
        .pointer("/tags/0")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn build(
    path: &str,
    method: &str,
    operation: &Value,
    components: &Map<String, Value>,
    taken: &mut HashSet<String>,
) -> Option<Tool> {
    let http = Method::from_bytes(method.to_ascii_uppercase().as_bytes()).ok()?;
    let tag = tag_of(operation);
    let operation_id = operation
        .get("operationId")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{method}{}", path.replace('/', "_")));
    let name = unique_name(path, &operation_id, taken);

    let mut properties = Map::new();
    let mut required = Vec::new();
    let mut path_params = Vec::new();
    let mut query_params = Vec::new();
    for parameter in operation
        .get("parameters")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(param_name) = parameter.get("name").and_then(Value::as_str) else {
            continue;
        };
        let location = parameter.get("in").and_then(Value::as_str).unwrap_or("");
        let mut schema = parameter
            .get("schema")
            .map(|schema| inline(schema, components, &mut Vec::new(), 0))
            .unwrap_or_else(|| json!({ "type": "string" }));
        if let (Some(description), Some(object)) = (
            parameter.get("description").and_then(Value::as_str),
            schema.as_object_mut(),
        ) {
            object
                .entry("description")
                .or_insert_with(|| Value::String(description.to_owned()));
        }
        match location {
            "path" => {
                path_params.push(param_name.to_owned());
                required.push(Value::String(param_name.to_owned()));
            }
            "query" => {
                query_params.push(param_name.to_owned());
                if parameter.get("required").and_then(Value::as_bool) == Some(true) {
                    required.push(Value::String(param_name.to_owned()));
                }
            }
            _ => continue,
        }
        properties.insert(param_name.to_owned(), schema);
    }

    let body_schema = operation
        .pointer("/requestBody/content/application~1json/schema")
        .map(|schema| inline(schema, components, &mut Vec::new(), 0));
    let has_body = body_schema.is_some();
    let body_required = operation
        .pointer("/requestBody/required")
        .and_then(Value::as_bool)
        .unwrap_or(has_body);
    if let Some(schema) = body_schema {
        properties.insert(BODY_ARG.to_owned(), schema);
        if body_required {
            required.push(Value::String(BODY_ARG.to_owned()));
        }
    }
    properties.insert(
        CANVAS_ARG.to_owned(),
        json!({
            "type": "string",
            "description": "Optional canvas id sent as X-Canvas-Id: reads and writes then also see and target that canvas' own scope",
        }),
    );

    let read_only = http == Method::GET || (http == Method::POST && READING_POSTS.contains(&path));
    let destructive = http == Method::DELETE
        || path.ends_with("/revert")
        || path.ends_with("/split")
        || path.ends_with("/merge")
        || path.ends_with("/reject");

    Some(Tool {
        title: title(&operation_id, tag.as_deref()),
        description: describe(method, path, operation, tag.as_deref()),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        name,
        method: http,
        path: path.to_owned(),
        path_params,
        query_params,
        has_body,
        body_required,
        read_only,
        destructive,
    })
}

fn unique_name(path: &str, operation_id: &str, taken: &mut HashSet<String>) -> String {
    let group = path
        .split('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or("")
        .replace('-', "_");
    let base = if group.is_empty() || operation_id.contains(&stem(&group)) {
        operation_id.to_owned()
    } else {
        format!("{group}_{operation_id}")
    };
    let mut base: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    base.truncate(MAX_NAME_LEN - 4);
    let mut name = base.clone();
    let mut counter = 2;
    while taken.contains(&name) {
        name = format!("{base}_{counter}");
        counter += 1;
    }
    taken.insert(name.clone());
    name
}

fn stem(tag: &str) -> String {
    let tag = tag.to_owned();
    if let Some(head) = tag.strip_suffix("ies") {
        return format!("{head}y");
    }
    tag.strip_suffix('s').map(str::to_owned).unwrap_or(tag)
}

fn title(operation_id: &str, tag: Option<&str>) -> String {
    let words = operation_id.replace('_', " ");
    match tag {
        Some(tag) => format!("{tag}: {words}"),
        None => words,
    }
}

fn describe(method: &str, path: &str, operation: &Value, tag: Option<&str>) -> String {
    let mut lines = Vec::new();
    for key in ["summary", "description"] {
        if let Some(text) = operation.get(key).and_then(Value::as_str) {
            let text = text.trim();
            if !text.is_empty() {
                lines.push(text.to_owned());
            }
        }
    }
    lines.push(format!(
        "Ledgerscope API {} {path}{}",
        method.to_ascii_uppercase(),
        tag.map(|tag| format!(" ({tag})")).unwrap_or_default()
    ));
    if let Some(responses) = operation.get("responses").and_then(Value::as_object) {
        for (status, response) in responses {
            if let Some(text) = response.get("description").and_then(Value::as_str) {
                lines.push(format!("{status}: {text}"));
            }
        }
    }
    lines.join("\n")
}

fn inline(
    value: &Value,
    components: &Map<String, Value>,
    stack: &mut Vec<String>,
    depth: usize,
) -> Value {
    match value {
        Value::Object(object) => {
            if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                let name = reference
                    .strip_prefix("#/components/schemas/")
                    .unwrap_or(reference)
                    .to_owned();
                let mut resolved = match components.get(&name) {
                    Some(target) if !stack.contains(&name) && depth < MAX_REF_DEPTH => {
                        stack.push(name.clone());
                        let resolved = inline(target, components, stack, depth + 1);
                        stack.pop();
                        resolved
                    }
                    _ => {
                        json!({ "type": "object", "description": format!("{name}, same shape as above") })
                    }
                };
                if let Some(target) = resolved.as_object_mut() {
                    for (key, sibling) in object {
                        if key != "$ref" {
                            target.insert(key.clone(), inline(sibling, components, stack, depth));
                        }
                    }
                }
                return resolved;
            }
            Value::Object(
                object
                    .iter()
                    .map(|(key, child)| (key.clone(), inline(child, components, stack, depth)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| inline(item, components, stack, depth))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> Value {
        json!({
            "paths": {
                "/labels": {
                    "get": {
                        "operationId": "labels",
                        "tags": ["labels"],
                        "parameters": [{ "name": "chain_id", "in": "query", "schema": { "type": "integer" } }],
                        "responses": { "200": { "description": "Labels you can see" } }
                    },
                    "post": {
                        "operationId": "create_label",
                        "tags": ["labels"],
                        "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Node" } } } },
                        "responses": {}
                    }
                },
                "/labels/{label_id}": {
                    "delete": {
                        "operationId": "delete_label",
                        "tags": ["labels"],
                        "parameters": [{ "name": "label_id", "in": "path", "required": true, "schema": { "type": "string" } }],
                        "responses": {}
                    }
                },
                "/tls/links": { "get": { "operationId": "links", "tags": ["tls"], "responses": {} } },
                "/canvases/{canvas_id}/links": { "get": { "operationId": "links", "tags": ["canvases"], "responses": {} } },
                "/auth/login": { "post": { "operationId": "login", "tags": ["auth"], "responses": {} } }
            },
            "components": { "schemas": {
                "Node": { "type": "object", "properties": { "child": { "$ref": "#/components/schemas/Node" } } }
            } }
        })
    }

    #[test]
    fn builds_tools_and_skips_auth() {
        let catalog = Catalog::from_spec(&spec(), &Filter::default());
        let names: Vec<_> = catalog
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "canvases_links",
                "create_label",
                "delete_label",
                "labels",
                "tls_links"
            ]
        );
        let create = catalog
            .get("create_label")
            .map(|tool| tool.input_schema.clone());
        assert_eq!(
            create
                .as_ref()
                .and_then(|s| s.pointer("/properties/body/properties/child/type")),
            Some(&json!("object"))
        );
        assert!(
            catalog
                .get("delete_label")
                .is_some_and(|tool| tool.destructive)
        );
    }

    #[test]
    fn read_only_keeps_reads() {
        let filter = Filter {
            read_only: true,
            tags: None,
        };
        let catalog = Catalog::from_spec(&spec(), &filter);
        assert!(catalog.get("labels").is_some());
        assert!(catalog.get("create_label").is_none());
        assert!(catalog.get("delete_label").is_none());
    }
}
