//! OpenAPI specification and Swagger UI for the REST API.

use axum::response::IntoResponse;
use axum::Json;

pub(crate) async fn openapi_json() -> impl IntoResponse {
    match build_document() {
        Ok(doc) => Json(doc).into_response(),
        // 文档构造失败是服务端缺陷，必须显式暴露成 500：
        // 早期版本在这里用 `unreachable!`，一旦某块 json! 少了包装键，
        // 请求会 panic 而不是返回可诊断的错误（且会被 no-panic 检查判红）。
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            format!("OpenAPI document construction failed: {e}"),
        )
            .into_response(),
    }
}

mod paths;
mod schemas;

/// 构造完整的 OpenAPI 文档。
///
/// 每个分块都必须带自己的顶层包装键（`paths` / `schemas`），
/// 缺失说明分块写错了 —— 返回 `Err` 而不是静默丢弃，
/// 否则 Swagger UI 会莫名少掉一整批端点。
fn build_document() -> Result<serde_json::Value, String> {
    // 这份文档不能用单个 `json!` 字面量表达：serde_json 的 muncher 对每个 key
    // 都吃掉一层宏展开深度，而 lib.rs 固定了 `#![recursion_limit = "256"]`。
    // 一份完整的 OpenAPI 文档（全部路径 + 全部 schema）远超这个上限，
    // 直接展开会报 "recursion limit reached while expanding $crate::json_internal"。
    // 所以这里按章节切成多个较小的 `json!`，再用 `extend` 合并。
    // 拆分的唯一约束是：每个 `json!` 字面量自身都要在 256 层以内。
    let mut path_chunks: Vec<serde_json::Value> = Vec::new();

    path_chunks.push(paths::paths_chunk_1());

    path_chunks.push(paths::paths_chunk_2());

    path_chunks.push(paths::paths_chunk_3());

    path_chunks.push(paths::paths_chunk_4());

    path_chunks.push(paths::paths_chunk_5());

    // 每块都带一层 `{"paths": { ... }}` 包装，直接 `extend` 会互相覆盖同名 key。
    // 先把包装层拆掉再合并，才能得到扁平的路径表。
    fn flatten(
        chunk: serde_json::Value,
        key: &str,
        into: &mut serde_json::Map<String, serde_json::Value>,
    ) -> Result<(), String> {
        match chunk.get(key).and_then(serde_json::Value::as_object) {
            Some(block) => {
                into.extend(block.iter().map(|(k, v)| (k.clone(), v.clone())));
                Ok(())
            },
            None => Err(format!("OpenAPI 分块缺少顶层包装键 `{key}`")),
        }
    }
    let mut all_paths = serde_json::Map::new();
    for chunk in path_chunks {
        flatten(chunk, "paths", &mut all_paths)?;
    }

    let mut schema_chunks: Vec<serde_json::Value> = Vec::new();

    schema_chunks.push(schemas::schemas_chunk_1());

    schema_chunks.push(schemas::schemas_chunk_2());

    schema_chunks.push(schemas::schemas_chunk_3());

    schema_chunks.push(schemas::schemas_chunk_4());

    schema_chunks.push(schemas::schemas_chunk_5());

    let mut all_schemas = serde_json::Map::new();
    for chunk in schema_chunks {
        flatten(chunk, "schemas", &mut all_schemas)?;
    }

    Ok(serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Sisyphus Bridge REST API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "REST API for the Sisyphus Cognitive Engine. Every response carries an `x-trace-id` header: the value is echoed from the request when present and valid, otherwise generated. Use it to correlate the request with its tool/LLM log lines and SSE events (event payload key `trace_id`)."
        },
        "servers": [{"url": "http://localhost:8080", "description": "Local dev"}],
        "paths": serde_json::Value::Object(all_paths),
        "components": {
            "schemas": serde_json::Value::Object(all_schemas),
            // 与 `http/mod.rs` 的 bearer/JWT 中间件对应；`security` 引用必须可解析。
            "securitySchemes": {
                "bearerAuth": {
                    "type": "http",
                    "scheme": "bearer",
                    "bearerFormat": "JWT or static token"
                }
            }
        }
    }))
}

pub(crate) async fn swagger_ui_handler() -> impl IntoResponse {
    let html = r#"<!DOCTYPE html>
<html>
<head>
  <title>Sisyphus Bridge API</title>
  <link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css" />
</head>
<body>
  <div id="swagger-ui"></div>
  <script src="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
  <script>
    SwaggerUIBundle({
      url: '/openapi.json',
      dom_id: '#swagger-ui',
    });
  </script>
</body>
</html>"#;
    (
        [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// 收集文档里出现的所有 `#/components/schemas/X` 引用名
    fn collect_refs(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, val) in m {
                    if k == "$ref" {
                        if let Some(name) = val.as_str().and_then(|s| s.rsplit('/').next()) {
                            out.push(name.to_string());
                        }
                    } else {
                        collect_refs(val, out);
                    }
                }
            },
            Value::Array(a) => {
                for x in a {
                    collect_refs(x, out);
                }
            },
            _ => {},
        }
    }

    /// 走真实 handler 取出文档 —— 与客户端拿到的完全一致。
    /// 直接读源码里的 json! 字面量会漏掉 handler 层可能做的加工。
    async fn doc() -> Value {
        let resp = openapi_json().await.into_response();
        assert_eq!(resp.status(), 200);
        let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.expect("应能读取响应体");
        serde_json::from_slice(&body).expect("OpenAPI 文档必须是合法 JSON")
    }

    /// 每个 `$ref` 都必须指向真实存在的 schema。
    ///
    /// 悬空引用不会让 `/openapi.json` 返回错误 —— 它照常返回 200，
    /// Swagger UI 却在渲染时才报错，开发者看到的是空白页。
    /// 没有这个测试，悬空引用会一直潜伏。
    #[tokio::test]
    async fn every_schema_ref_resolves() {
        let doc = doc().await;
        let schemas = doc
            .pointer("/components/schemas")
            .and_then(Value::as_object)
            .expect("必须存在 components.schemas");

        let mut refs = Vec::new();
        collect_refs(&doc, &mut refs);
        assert!(!refs.is_empty(), "应至少存在一些 $ref 引用");

        let dangling: Vec<_> =
            refs.iter().filter(|name| !schemas.contains_key(name.as_str())).collect();
        assert!(
            dangling.is_empty(),
            "以下 $ref 指向不存在的 schema（Swagger UI 会渲染失败）: {dangling:?}"
        );
    }

    /// 每个 `security` 引用都必须指向已定义的 security scheme。
    ///
    /// 未定义的 scheme 不会让 `/openapi.json` 报错，但 Swagger UI 无法正确渲染
    /// 鉴权入口，且文档与 `http/mod.rs` 的鉴权中间件容易脱节。
    #[tokio::test]
    async fn security_requirements_reference_defined_schemes() {
        let doc = doc().await;
        let schemes = doc
            .pointer("/components/securitySchemes")
            .and_then(Value::as_object)
            .expect("必须存在 components.securitySchemes");
        let paths = doc.pointer("/paths").and_then(Value::as_object).expect("paths");

        let mut missing = Vec::new();
        for item in paths.values() {
            let Some(ops) = item.as_object() else {
                continue;
            };
            for op in ops.values() {
                let Some(reqs) = op.get("security").and_then(Value::as_array) else {
                    continue;
                };
                for req in reqs {
                    let Some(req) = req.as_object() else { continue };
                    for name in req.keys() {
                        if !schemes.contains_key(name) {
                            missing.push(name.clone());
                        }
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "以下 security scheme 未在 components.securitySchemes 中定义: {missing:?}"
        );
    }

    /// 每个 path 必须有至少一个操作，且 operationId 全局唯一。
    #[tokio::test]
    async fn operation_ids_are_unique() {
        let doc = doc().await;
        let paths = doc.pointer("/paths").and_then(Value::as_object).expect("paths");

        let mut seen = std::collections::HashSet::new();
        for (path, item) in paths {
            for (method, op) in item.as_object().expect("path 项应为对象") {
                if !matches!(method.as_str(), "get" | "post" | "put" | "delete" | "patch") {
                    continue;
                }
                let id = op
                    .get("operationId")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{method} {path} 缺少 operationId"));
                assert!(
                    seen.insert(id.to_string()),
                    "operationId 重复: {id}（OpenAPI 要求全局唯一，客户端代码生成会冲突）"
                );
            }
        }
    }

    /// 把 axum 的路径参数语法转为 OpenAPI 的
    ///
    /// `/api/sessions/:id` → `/api/sessions/{id}`
    fn normalize_axum_path(path: &str) -> String {
        let mut out = String::with_capacity(path.len() + 4);
        let mut chars = path.chars().peekable();
        while let Some(c) = chars.next() {
            if c != ':' {
                out.push(c);
                continue;
            }
            let mut name = String::new();
            while let Some(&n) = chars.peek() {
                if n == '/' || n == '}' {
                    break;
                }
                name.push(n);
                chars.next();
            }
            out.push('{');
            out.push_str(&name);
            out.push('}');
        }
        out
    }

    /// OpenAPI 必须覆盖所有对外暴露的路由。
    ///
    /// 未收录的端点在 Swagger UI 里完全不可见 —— 开发者看到的是
    /// 「接口不存在」，而不是「文档漏了」。这不是文档洁癖问题：
    /// 上一轮就发现 `/api/events` 整条 SSE 链路从未进过文档。
    #[tokio::test]
    async fn every_route_is_documented() {
        use axum::routing::MethodRouter;
        let _ = std::any::type_name::<MethodRouter>();

        let doc = doc().await;
        let paths = doc.pointer("/paths").and_then(Value::as_object).expect("paths");

        // 从路由表读取真实注册的路径
        let mod_src = include_str!("http/mod.rs");

        // `.route(...)` 的实参经常跨行书写。只看单行会漏掉它们，于是这些
        // 路由既没进文档、门禁也看不见 —— 门禁静默失去覆盖。先把整段
        // `.route(` … `)` 收成一条逻辑记录再解析。
        fn methods_in(body: &str) -> Vec<String> {
            const METHODS: [&str; 6] = ["get", "post", "put", "delete", "patch", "head"];
            let mut out = Vec::new();
            // The method is the identifier immediately preceding '(' — e.g.
            // `get(list_sops_handler).post(save_sop_handler)`. Scanning inside
            // the parentheses instead would read handler names, not methods.
            for ident in body.split('(').map(|chunk| {
                chunk
                    .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or_default()
            }) {
                if METHODS.contains(&ident.to_ascii_lowercase().as_str()) {
                    out.push(ident.to_uppercase());
                }
            }
            out
        }

        let mut routes: Vec<(String, String)> = Vec::new();
        let mut pending: Option<String> = None;
        for raw in mod_src.lines() {
            let line = raw.trim();
            let chunk = match pending.take() {
                Some(mut buf) => {
                    buf.push(' ');
                    buf.push_str(line);
                    Some(buf)
                },
                None => line.strip_prefix(".route(").map(|rest| rest.to_string()),
            };
            let Some(buf) = chunk else { continue };
            if !buf.ends_with(')') {
                pending = Some(buf);
                continue;
            }
            let Some((path, body)) = buf.split_once(',') else {
                continue;
            };
            let path = path.trim().trim_matches('"').to_string();
            if path.starts_with("/dashboard") || path.is_empty() {
                continue;
            }
            for m in methods_in(body) {
                routes.push((m, path.clone()));
            }
        }

        assert!(
            routes.len() > 30,
            "路由解析明显失败，只读到 {} 条",
            routes.len()
        );

        // OpenAPI 不描述文档自身
        const DOC_ROUTES: [&str; 2] = ["/openapi.json", "/swagger-ui/*rest"];

        let undocumented: Vec<String> = routes
            .iter()
            .filter(|(_, p)| !DOC_ROUTES.contains(&p.as_str()))
            .filter(|(method, path)| {
                // axum 路径参数 `:id` → OpenAPI 路径参数 `{id}`。
                // 必须成对替换：只把 `:` 换成 `{` 会得到 `{id` 这种残缺形式，
                // 与文档永远匹配不上，测试会误报一堆假阳性。
                let oa_path = normalize_axum_path(path);
                let m_lower = method.to_lowercase();
                !paths.contains_key(&oa_path)
                    || !paths[&oa_path]
                        .as_object()
                        .map(|op| op.contains_key(&m_lower))
                        .unwrap_or(false)
            })
            .map(|(m, p)| format!("{m} {p}"))
            .collect();

        assert!(
            undocumented.is_empty(),
            "以下路由未收录进 OpenAPI（Swagger UI 中不可见）:\n  {}",
            undocumented.join("\n  ")
        );
    }

    /// composite 的失败响应必须声明，且必须带 `sse_sop_id`。
    ///
    /// 该端点的失败路径有个特殊之处：执行期间的事件**已经广播**到 SSE，
    /// 而 `sse_sop_id` 由服务端生成、客户端无从推算（对比 `/api/execute`
    /// 的 sop_id 由客户端自己提供）。所以失败时若不在文档里声明这个字段，
    /// 客户端按 schema 生成的类型就看不到它 —— 于是「收到了事件，却不知道
    /// 该订阅哪个 sop_id」。
    ///
    /// 这里不能只靠实现侧的测试：handler 返回了字段，不代表文档承诺了它。
    /// 契约是给消费方看的，必须由文档本身来断言。
    #[tokio::test]
    async fn composite_failure_contract_documents_sse_sop_id() {
        let doc = doc().await;

        let responses = doc
            .pointer("/paths/~1api~1execute~1composite/post/responses")
            .and_then(Value::as_object)
            .expect("composite 端点应声明 responses");

        assert!(
            responses.contains_key("500"),
            "composite 端点必须声明 500 响应，实际只有 {:?}",
            responses.keys().collect::<Vec<_>>()
        );

        // 500 指向的 schema 必须含 sse_sop_id
        let schema_name = responses
            .get("500")
            .and_then(|r| r.pointer("/content/application~1json/schema/$ref"))
            .and_then(Value::as_str)
            .and_then(|r| r.rsplit('/').next())
            .expect("500 响应应通过 $ref 指向一个具名 schema");
        assert_eq!(schema_name, "CompositeExecuteErrorResponse");

        let props = doc
            .pointer("/components/schemas/CompositeExecuteErrorResponse/properties")
            .and_then(Value::as_object)
            .expect("CompositeExecuteErrorResponse 应有 properties");
        assert!(
            props.contains_key("sse_sop_id"),
            "失败响应 schema 必须声明 sse_sop_id，否则客户端看不到该字段"
        );
        assert!(props.contains_key("error"), "失败响应 schema 应声明 error");

        // 成功响应也要带同一个字段，两个响应的契约才对得上
        let ok_props = doc
            .pointer("/components/schemas/CompositeExecuteResponse/properties")
            .and_then(Value::as_object)
            .expect("CompositeExecuteResponse 应有 properties");
        assert!(
            ok_props.contains_key("sse_sop_id"),
            "成功响应 schema 应声明 sse_sop_id，与失败响应保持一致"
        );
    }

    /// `http/mod.rs` 注册的每条路由都必须出现在 OpenAPI 文档中。
    ///
    /// 手工维护的文档最典型的退化是「新端点忘了写文档」：`/openapi.json`
    /// 照常返回 200、Swagger UI 也正常渲染，只是少了一整块端点，没人会发现。
    /// 这里直接扫描路由注册源码，与文档的 `paths` 做集合比对。
    #[tokio::test]
    async fn test_every_registered_route_is_documented() {
        let source = include_str!("http/mod.rs");
        let doc = doc().await;
        let documented: std::collections::HashSet<String> = doc
            .pointer("/paths")
            .and_then(Value::as_object)
            .expect("paths")
            .keys()
            .cloned()
            .collect();

        let mut missing = Vec::new();
        for raw in registered_routes(source) {
            let path = normalize_route(&raw);
            // 自描述端点（文档本身与 Swagger UI）不必写进自己的文档。
            if path == "/openapi.json" || path == "/swagger-ui/{rest}" {
                continue;
            }
            if !documented.contains(&path) {
                missing.push(path);
            }
        }
        assert!(
            missing.is_empty(),
            "以下路由未写入 OpenAPI 文档: {missing:?}"
        );
    }

    /// 从路由注册源码里提取 `.route("...")` 的第一个字符串参数。
    fn registered_routes(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = source;
        while let Some(idx) = rest.find(".route(") {
            rest = &rest[idx + ".route(".len()..];
            let trimmed = rest.trim_start();
            let Some(stripped) = trimmed.strip_prefix('"') else {
                continue;
            };
            if let Some(end) = stripped.find('"') {
                out.push(stripped[..end].to_string());
                rest = &stripped[end..];
            }
        }
        out
    }

    /// axum 路径参数 `:id` / 通配 `*rest` → OpenAPI `{id}` / `{rest}`。
    fn normalize_route(route: &str) -> String {
        let mut out = String::with_capacity(route.len());
        let mut chars = route.chars().peekable();
        while let Some(c) = chars.next() {
            if c == ':' || c == '*' {
                out.push('{');
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_alphanumeric() || n == '_' {
                        out.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push('}');
            } else {
                out.push(c);
            }
        }
        out
    }
}
