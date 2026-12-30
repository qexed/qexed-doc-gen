//! Qexed 文档生成器：从 `qexed_protocol` 的 `packet_docs.json` 与 `qexed_doc` 导出的配置 schema
//! 生成 Markdown 文档树：
//!
//! ```text
//! <out>/
//! ├── index.md
//! ├── protocol/
//! │   ├── index.md
//! │   └── packets/<slug>.md
//! └── config/
//!     ├── index.md
//!     └── <path>/<name>.md
//! ```
//!
//! 使用：
//! - `cargo run -- --out docs`
//! - `cargo run -- --out docs --lang en`
//! - `cargo run -- --out docs --only protocol`
//! - `cargo run -- --out docs --only config`

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use qexed_doc::minecraft::MinecraftCatalog;
use qexed_doc::protocol::ProtocolCatalog;
use qexed_doc::serde_json::Value;
use qexed_doc::{DocField, DocI18nText, DocSchema, ExportItem, I18nTextKind, interpolate};
use qexed_language::{Translations, embedded_json, key_layout};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Only {
    All,
    Protocol,
    Config,
    Minecraft,
}

struct Options {
    out: String,
    lang: String,
    only: Only,
    help: bool,
}

fn usage() -> String {
    [
        "用法: qexed-doc-gen [--out <dir>] [--lang <zh-CN|en>] [--only all|protocol|config|minecraft]",
        "",
        "选项:",
        "  --out, -o <dir>     输出目录（默认 docs）",
        "  --lang <lang>       配置文档语言（默认 zh-CN；其它值使用内嵌 en 兜底）",
        "  --only <kind>       只生成 all（默认）/ protocol / config / minecraft",
        "  -h, --help          显示本帮助",
    ]
    .join("\n")
}

fn parse_args() -> Result<Options, String> {
    let mut opts = Options {
        out: "docs".to_string(),
        lang: "zh-CN".to_string(),
        only: Only::All,
        help: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => opts.help = true,
            "--out" | "-o" => {
                opts.out = args
                    .next()
                    .ok_or_else(|| "--out 缺少目录参数".to_string())?;
            }
            "--lang" => {
                opts.lang = args
                    .next()
                    .ok_or_else(|| "--lang 缺少语言参数".to_string())?;
            }
            "--only" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--only 缺少取值（all|protocol|config）".to_string())?;
                opts.only = match value.as_str() {
                    "all" => Only::All,
                    "protocol" | "proto" => Only::Protocol,
                    "config" | "configs" => Only::Config,
                    "minecraft" | "mc" => Only::Minecraft,
                    other => return Err(format!("未知 --only 取值：{other}")),
                };
            }
            other if other.starts_with('-') => {
                return Err(format!("未知参数：{other}"));
            }
            other => {
                return Err(format!("多余的参数：{other}"));
            }
        }
    }
    Ok(opts)
}

fn main() -> ExitCode {
    let opts = match parse_args() {
        Ok(opts) => opts,
        Err(err) => {
            let _ = writeln!(std::io::stderr(), "error: {err}\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    if opts.help {
        let _ = writeln!(std::io::stdout(), "{}", usage());
        return ExitCode::SUCCESS;
    }
    match run(&opts) {
        Ok(summary) => {
            let _ = writeln!(std::io::stdout(), "{summary}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            let _ = writeln!(std::io::stderr(), "error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(opts: &Options) -> Result<String, String> {
    let out = Path::new(&opts.out);
    fs::create_dir_all(out).map_err(|e| format!("创建输出目录 {} 失败：{e}", out.display()))?;

    let mut protocol_pages = 0usize;
    let mut config_pages = 0usize;
    let mut minecraft_pages = 0usize;
    let mut catalog_stats = None;
    let mut minecraft_stats = None;

    if opts.only == Only::All || opts.only == Only::Protocol {
        let catalog = ProtocolCatalog::from_json_str(qexed_protocol::packet_docs::PACKET_DOCS_JSON)
            .map_err(|e| format!("解析 packet_docs.json 失败：{e}"))?;
        catalog
            .validate()
            .map_err(|e| format!("packet_docs.json 无效：{e}"))?;
        let protocol_dir = out.join("protocol");
        let pages = catalog.render_markdown_pages();
        protocol_pages = pages.len();
        for (relative, content) in pages {
            write_relative(&protocol_dir, &relative, &content)?;
        }
        catalog_stats = Some((
            catalog.stats.protocols,
            catalog.stats.combos,
            catalog.stats.typed + catalog.stats.empty + catalog.stats.opaque,
        ));
    }

    if opts.only == Only::All || opts.only == Only::Config {
        let translations = load_translations(&opts.lang)?;
        let config_items = collect_config_items()?;
        let config_dir = out.join("config");
        config_pages = write_config_docs(&config_dir, &config_items, &translations, &opts.lang)?;
    }

    if opts.only == Only::All || opts.only == Only::Minecraft {
        let catalog =
            MinecraftCatalog::from_json_str(qexed_play_world::registry_docs::MINECRAFT_DOCS_JSON)
                .map_err(|e| format!("解析 minecraft_docs.json 失败：{e}"))?;
        catalog
            .validate()
            .map_err(|e| format!("minecraft_docs.json 无效：{e}"))?;
        let stats = catalog.stats();
        let minecraft_dir = out.join("minecraft");
        let pages = catalog.render_markdown_pages();
        minecraft_pages = pages.len();
        for (relative, content) in pages {
            write_relative(&minecraft_dir, &relative, &content)?;
        }
        minecraft_stats = Some((catalog.game_version.clone(), stats.categories, stats.entries));
    }

    if opts.only == Only::All {
        write_root_index(
            out,
            catalog_stats,
            config_pages,
            minecraft_stats
                .as_ref()
                .map(|(version, categories, entries)| (version.as_str(), *categories, *entries)),
        )?;
    }

    Ok(format!(
        "generated docs into {}: protocol_pages={protocol_pages}, config_pages={config_pages}, minecraft_pages={minecraft_pages}",
        out.display()
    ))
}

fn write_relative(base: &Path, relative: &str, content: &str) -> Result<(), String> {
    let path = base.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
    }
    fs::write(&path, content).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

fn load_translations(lang: &str) -> Result<Translations, String> {
    Translations::from_json(embedded_json(lang))
        .map_err(|e| format!("解析内嵌语言表 {lang} 失败：{e}"))
}

fn collect_config_items() -> Result<Vec<ExportItem>, String> {
    // 显式列出当前实现 `qexed_config::Config + qexed_doc::DocSchemaOf` 的配置；
    // 新增配置 crate 时在此追加一行即可（可同时获得默认 TOML 与字段 schema）。
    let mut items = vec![
        ExportItem::of::<qexed_language::config::LanguageConfig>()
            .map_err(|e| format!("导出 LanguageConfig 失败：{e}"))?,
        ExportItem::of::<qexed_log::config::LogConfig>()
            .map_err(|e| format!("导出 LogConfig 失败：{e}"))?,
        ExportItem::of::<qexed_network::config::TcpConnectConfig>()
            .map_err(|e| format!("导出 TcpConnectConfig 失败：{e}"))?,
    ];
    items.sort_by(|a, b| a.path.cmp(b.path).then_with(|| a.name.cmp(b.name)));
    // 防止相同路由写入同一文件。
    let mut seen = BTreeMap::new();
    for item in &items {
        let route = config_route(item);
        if let Some(prev) = seen.insert(route.clone(), item.name) {
            return Err(format!(
                "配置路由重复：{route}（{} 与 {}）",
                prev, item.name
            ));
        }
    }
    Ok(items)
}

fn sanitize_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('.');
    if trimmed.is_empty() {
        "config".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 配置相对路径：`<path 段>/<name>.slug 后>.md`。
fn config_route(item: &ExportItem) -> String {
    let mut segments: Vec<String> = item
        .path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(sanitize_segment)
        .collect();
    segments.push(sanitize_segment(item.name));
    format!("{}.md", segments.join("/"))
}

fn write_config_docs(
    config_dir: &Path,
    items: &[ExportItem],
    translations: &Translations,
    lang: &str,
) -> Result<usize, String> {
    let mut index = String::new();
    let _ = writeln!(index, "# 配置文件文档");
    let _ = writeln!(index);
    let _ = writeln!(
        index,
        "> 由 `qexed-doc-gen` 从 `qexed_doc` 导出的配置 schema 生成，语言：{lang}"
    );
    let _ = writeln!(index);
    let _ = writeln!(index, "| 配置 | 路径 | 字段数 | 说明 |");
    let _ = writeln!(index, "| --- | --- | --- | --- |");
    for item in items {
        let route = config_route(item);
        let schema_title = translated_name(translations, &item.schema.key, &item.schema.name);
        let schema_desc = translated_schema_desc(translations, &item.schema);
        let desc = schema_desc.unwrap_or(schema_title);
        let _ = writeln!(
            index,
            "| [`{}`]({route}) | `{}` | {} | {} |",
            item.name,
            item.path,
            item.schema.flatten().len(),
            md_cell(&desc)
        );
    }
    let _ = writeln!(index);
    write_relative(config_dir, "index.md", &index)?;

    let mut count = 0usize;
    for item in items {
        let route = config_route(item);
        let content = render_config_markdown(item, translations);
        write_relative(config_dir, &route, &content)?;
        count += 1;
    }
    Ok(count)
}

fn render_config_markdown(item: &ExportItem, translations: &Translations) -> String {
    let schema = &item.schema;
    let mut out = String::new();
    let title = translated_name(translations, &schema.key, &schema.name);
    let _ = writeln!(out, "# `{}` — {title}", item.name);
    let _ = writeln!(out);
    if let Some(desc) = translated_schema_desc(translations, schema) {
        let _ = writeln!(out, "{desc}");
        let _ = writeln!(out);
    }
    let _ = writeln!(out, "- 配置路径：`{}` / 名称：`{}`", item.path, item.name);
    let _ = writeln!(out, "- Schema：`{}`（`{}`）", schema.name, schema.key);
    let _ = writeln!(out, "- 字段数：{}", schema.flatten().len());
    if !schema.secrets.is_empty() {
        let _ = writeln!(
            out,
            "- 机密字段模式：{}",
            schema
                .secrets
                .iter()
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join("、")
        );
    }
    if !schema.secret_placeholder.is_empty() {
        let _ = writeln!(
            out,
            "- 机密占位符：`{}`",
            md_cell(&schema.secret_placeholder)
        );
    }
    let _ = writeln!(out);

    let fields = schema.flatten();
    let _ = writeln!(out, "## 字段");
    let _ = writeln!(out);
    if fields.is_empty() {
        let _ = writeln!(out, "（该配置没有字段）");
        let _ = writeln!(out);
    } else {
        let _ = writeln!(out, "| 字段 | 名称 | 类型 | 必填 | 默认值 | 说明 |");
        let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
        for field in &fields {
            let display_name = translated_name(translations, &field.key, "");
            let display_name = if display_name.is_empty() {
                "—".to_string()
            } else {
                md_cell(&display_name)
            };
            let required = if field.optional { "否" } else { "是" };
            let default = format_default(field);
            let desc = render_field_notes(field, translations);
            let _ = writeln!(
                out,
                "| `{}` | {} | `{}` | {} | {} | {} |",
                field.path,
                display_name,
                md_cell(&field.value_type),
                required,
                default,
                desc
            );
        }
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "## 默认配置");
    let _ = writeln!(out);
    if item.data.trim().is_empty() {
        let _ = writeln!(out, "（默认配置为空）");
    } else {
        let _ = writeln!(out, "```toml");
        for line in item.data.lines() {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "```");
    }
    let _ = writeln!(out);
    out
}

fn translated_name(translations: &Translations, key: &str, fallback: &str) -> String {
    if key.is_empty() {
        return fallback.to_string();
    }
    translations
        .get(&key_layout::name(key))
        .map(str::to_string)
        .unwrap_or_else(|| fallback.to_string())
}

fn translated_schema_desc(translations: &Translations, schema: &DocSchema) -> Option<String> {
    let template = translations.get(&key_layout::desc(&schema.key))?;
    Some(interpolate(template, &schema.values))
}

fn translated_variants(field: &DocField, translations: &Translations) -> Vec<String> {
    let source: Vec<&str> = if !field.variants.is_empty() {
        field.variants.iter().map(String::as_str).collect()
    } else {
        field.select.iter().map(String::as_str).collect()
    };
    source
        .into_iter()
        .map(|variant| {
            if field.key.is_empty() {
                variant.to_string()
            } else {
                translations
                    .get(&key_layout::variant(&field.key, variant))
                    .map(str::to_string)
                    .unwrap_or_else(|| variant.to_string())
            }
        })
        .collect()
}

fn format_default(field: &DocField) -> String {
    match &field.default {
        None | Some(Value::Null) => "—".to_string(),
        Some(value) => format_value(value),
    }
}

fn format_value(value: &Value) -> String {
    match value {
        Value::Null => "—".to_string(),
        Value::Bool(b) => format!("`{b}`"),
        Value::Number(n) => format!("`{n}`"),
        Value::String(s) => format!("`{}`", md_cell(s)),
        other => format!("`{}`", md_cell(&other.to_string())),
    }
}

fn render_i18n_text(
    text: &DocI18nText,
    translations: &Translations,
    values: &BTreeMap<String, Value>,
) -> String {
    match text.kind {
        I18nTextKind::I18n => interpolate(&translations.t(&text.value), values),
        I18nTextKind::Text => interpolate(&text.value, values),
    }
}

fn render_field_notes(field: &DocField, translations: &Translations) -> String {
    let variants = translated_variants(field, translations);
    let mut values = field.values.clone();
    if !variants.is_empty() && !values.contains_key("variants") {
        values.insert("variants".to_string(), Value::String(variants.join("/")));
    }
    if let (Some(default), false) = (&field.default, values.contains_key("default")) {
        values.insert(
            "default".to_string(),
            Value::String(match default {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            }),
        );
    }

    let mut notes = Vec::new();
    let desc_template = (!field.key.is_empty())
        .then(|| translations.get(&key_layout::desc(&field.key)))
        .flatten();
    if let Some(template) = desc_template {
        notes.push(interpolate(template, &values));
    } else if let Some(document) = &field.document {
        notes.push(document.clone());
    }
    let template_has_variants = desc_template
        .map(|template| template.contains("%{variants}"))
        .unwrap_or(false);
    if !variants.is_empty() && !template_has_variants {
        notes.push(format!("可选值：{}", variants.join(" / ")));
    }
    if let (Some(min), Some(max)) = (field.min, field.max) {
        notes.push(format!("范围：{min}..={max}"));
    } else if let Some(min) = field.min {
        notes.push(format!("最小值：{min}"));
    } else if let Some(max) = field.max {
        notes.push(format!("最大值：{max}"));
    }
    if !field.aliases.is_empty() {
        notes.push(format!("别名：{}", field.aliases.join(" / ")));
    }
    if field.flattened {
        notes.push("平铺展开".to_string());
    }
    if !field.writable {
        notes.push("只读".to_string());
    }
    if field.password {
        notes.push("机密字段".to_string());
    }
    if field.check.is_some() {
        notes.push("含自定义校验".to_string());
    }
    if let Some(tip) = &field.tip {
        notes.push(format!(
            "提示：{}",
            render_i18n_text(tip, translations, &values)
        ));
    }
    if let Some(warn) = &field.warn {
        notes.push(format!(
            "警告：{}",
            render_i18n_text(warn, translations, &values)
        ));
    }
    if notes.is_empty() {
        "—".to_string()
    } else {
        notes
            .iter()
            .map(|note| md_cell(note))
            .collect::<Vec<_>>()
            .join("<br>")
    }
}

fn write_root_index(
    out: &Path,
    catalog_stats: Option<(usize, usize, usize)>,
    config_pages: usize,
    minecraft_stats: Option<(&str, usize, usize)>,
) -> Result<(), String> {
    let mut out_text = String::new();
    let _ = writeln!(out_text, "# Qexed 文档");
    let _ = writeln!(out_text);
    let _ = writeln!(out_text, "> 由 `qexed-doc-gen` 自动生成。");
    let _ = writeln!(out_text);
    if let Some((protocols, combos, _)) = catalog_stats {
        let _ = writeln!(
            out_text,
            "- [协议数据包](protocol/index.md) — {protocols} 个协议、{combos} 个包组合"
        );
    }
    if config_pages > 0 {
        let _ = writeln!(
            out_text,
            "- [配置文件](config/index.md) — {config_pages} 个配置 schema"
        );
    }
    if let Some((version, categories, entries)) = minecraft_stats {
        let _ = writeln!(
            out_text,
            "- [Minecraft 数据](minecraft/index.md) — {version} · {categories} 个分类、{entries} 条数据"
        );
    }
    write_relative(out, "index.md", &out_text)
}

fn md_cell(text: &str) -> String {
    text.replace('|', "\\|")
        .replace('\r', "")
        .replace('\n', "<br>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use qexed_doc::protocol::{
        PacketDoc, PacketFieldDoc, PacketIdDoc, ProtocolCatalog, ProtocolDocStats,
        ProtocolVersionInfo,
    };

    fn sample_catalog() -> ProtocolCatalog {
        ProtocolCatalog {
            schema_version: 1,
            generated_by: "test".to_string(),
            protocols: vec![ProtocolVersionInfo {
                protocol: 779,
                versions: vec!["26.4.1".to_string()],
            }],
            stages: vec!["play".to_string()],
            directions: vec!["clientbound".to_string()],
            stats: ProtocolDocStats {
                protocols: 1,
                release_versions: 1,
                combos: 1,
                modules: 1,
                typed: 1,
                empty: 0,
                opaque: 0,
                field_decls: 1,
                partial_opaque: 0,
            },
            partial_opaque: vec![],
            packets: vec![PacketDoc {
                name: "minecraft:test".to_string(),
                module: "test".to_string(),
                stage: "play".to_string(),
                direction: "clientbound".to_string(),
                tier: "typed".to_string(),
                description: Some("示例数据包说明".to_string()),
                reason: None,
                protocols: vec![779],
                ids: vec![PacketIdDoc {
                    protocol: 779,
                    id: 1,
                }],
                fields: vec![PacketFieldDoc {
                    name: "value".to_string(),
                    ty: "VarInt".to_string(),
                    start: Some("26.4.1".to_string()),
                    end: Some("26.4.1".to_string()),
                    doc: None,
                }],
            }],
        }
    }

    #[test]
    fn sanitize_segment_is_path_safe() {
        assert_eq!(sanitize_segment("tcp_connect"), "tcp_connect");
        assert_eq!(sanitize_segment("../evil"), "_evil");
        assert!(!sanitize_segment("../evil").starts_with('.'));
        assert_eq!(sanitize_segment(""), "config");
    }

    #[test]
    fn markdown_cell_escapes_pipes_and_newlines() {
        assert_eq!(md_cell("a|b\nc"), "a\\|b<br>c");
    }

    #[test]
    fn protocol_markdown_pages_render() {
        let catalog = sample_catalog();
        let pages = catalog.render_markdown_pages();
        assert_eq!(pages.len(), 2);
        assert!(pages[0].1.contains("minecraft:test"));
        assert!(pages[1].1.contains("示例数据包说明"));
    }

    #[test]
    fn translations_embedded_zh_cn_load() {
        let translations = load_translations("zh-CN").expect("zh-CN translations");
        assert!(!translations.is_empty());
        assert_eq!(translations.t("qexed.crates.log.config.LogConfig"), "日志");
    }

    #[test]
    fn minecraft_catalog_is_valid_and_renders_pages() {
        let catalog =
            MinecraftCatalog::from_json_str(qexed_play_world::registry_docs::MINECRAFT_DOCS_JSON)
                .expect("minecraft_docs.json");
        catalog.validate().expect("valid catalog");
        assert_eq!(catalog.game_version, "26.4.1");
        assert_eq!(catalog.protocol, 779);
        assert!(catalog.category("items").is_some());
        assert!(catalog.category("blocks").is_some());
        assert!(catalog.category("block_states").is_some());
        let pages = catalog.render_markdown_pages();
        assert_eq!(pages.len(), catalog.categories.len() + 1);
        assert_eq!(pages[0].0, "index.md");
        assert!(pages[0].1.contains("minecraft/index.md") || pages[0].1.contains("(items.md)"));
    }
}
