# qexed-doc-gen

Qexed 文档生成器：从 `qexed_protocol` 的 `packet_docs.json`、`qexed_play_world` 的
`minecraft_docs.json` 与 `qexed_doc` 导出的配置 schema 生成 Markdown 文档。

## 用法

```bash
# 生成全部文档到 docs/（默认）
cargo run -- --out docs

# 只生成协议数据包 / 配置文件 / Minecraft 数据文档
cargo run -- --out docs --only protocol
cargo run -- --out docs --only config
cargo run -- --out docs --only minecraft

# 切换配置文档语言（默认 zh-CN；其他值回退内嵌 en）
cargo run -- --out docs --lang en
```

## 输出结构

```text
docs/
├── index.md
├── protocol/
│   ├── index.md
│   └── packets/<slug>.md    # 305 个数据包页面
├── config/
│   ├── index.md
│   ├── language.md
│   ├── log.md
│   └── tcp_connect.md
└── minecraft/
    ├── index.md
    ├── items.md             # 物品（1686）
    ├── blocks.md            # 方块（1311）
    ├── block_states.md      # 方块状态（37840）
    ├── entities.md          # 实体类型（163）
    ├── biomes.md            # 生物群系（68）
    ├── mob_effects.md       # 状态效果（41）
    ├── potions.md           # 药水（48）
    ├── enchantments.md      # 附魔（30）
    ├── menus.md             # 菜单类型（26）
    ├── data_components.md   # 数据组件类型（123）
    └── <registry>.md        # 其余官方 26.4.1 注册表
```

- 协议文档来自 `qexed_protocol::packet_docs::PACKET_DOCS_JSON`，由 `qexed_doc::protocol::ProtocolCatalog` 渲染；
- 配置文档来自 `qexed_doc::ExportItem::of::<T>()`（`LanguageConfig` / `LogConfig` / `TcpConnectConfig`），
  使用 `qexed_language` 内嵌语言表翻译字段名称与说明，并附默认 TOML。
- Minecraft 数据文档来自 `qexed_play_world::registry_docs::MINECRAFT_DOCS_JSON`，由
  `qexed_doc::minecraft::MinecraftCatalog` 渲染；数据由
  `crates/status/qexed_play_world/tools/gen_minecraft_docs.py --apply` 生成，`--check` 做漂移校验。
- 新增配置 crate 时在 `src/main.rs` 的 `collect_config_items()` 追加一行 `ExportItem::of::<T>()`。

## 文档怎么写

### 1. 协议数据包（字段 / 包级说明）

`qexed_protocol` 的 `src/packets/*.rs` 与 `packet_docs.json` 都是由
`crates/protocol/qexed_protocol/tools/gen_packets.py` 生成的，**不要直接改生成文件**。
人工文案写在同目录的 `protocol_docs_overrides.json`：

```json
{
  "packets": {
    "minecraft:login": {
      "description": "Play 阶段的第一包（Join Game）。",
      "fields": {
        "player_id": "玩家实体网络 ID（i32）。"
      }
    },
    "minecraft:keep_alive": {
      "combos": {
        "play/clientbound": {
          "fields": {
            "id": "Play/Clientbound 的 KeepAlive ID。"
          }
        }
      }
    }
  }
}
```

- `packets.<包名>.description`：包级说明；
- `packets.<包名>.fields.<字段名>`：字段说明，替换该字段所有版本区间的生成注释；
- `packets.<包名>.combos.<stage>/<direction>.description|fields`：按组合精细覆盖；
- 未知包名、组合或字段会让 `gen_packets.py` 报错；
- 修改后运行 `python crates/protocol/qexed_protocol/tools/gen_packets.py --apply`，
  再更新本仓库 `Cargo.lock` 引用的 `qexed/qexed` 提交并重新生成文档。

字段的基础注释来自 `gen_packets.py` 的 `PATCHES` / `OVERRIDE_STRUCTS` 字段 doc 与
minecraft-data 映射说明；`protocol_docs_overrides.json` 是可选的最终人工覆盖层，
会同时写入生成 Rust 注释与 `packet_docs.json`，经 `qexed_doc::protocol::PacketDoc.description/doc` 渲染到 Markdown。

### 2. 配置文件（autodoc XML 与语言表）

配置字段的文档由两部分组成，**autodoc XML 不会原样显示在 Markdown 里**，它在编译期被
`#[derive(qexed_doc::Doc)]` 解析成 `DocSchema` 元数据，再由本生成器渲染：

| Rust 源码中的写法 | 生成的 schema / 渲染结果 |
| --- | --- |
| `/// \`\`\`autodoc` + `<Name>key</Name>` | `DocField.key`；作为 i18n 键查名称/说明，Markdown 显示“字段 / 名称 / 说明” |
| `<Default>值</Default>` | `DocField.default` → “默认值”列，并可通过 `%{default}` 插值进说明 |
| `<Value name="x">表达式</Value>` | 编译期求值进 `DocField.values["x"]`，供说明模板 `%{x}` 插值 |
| `<Attr name="writable" />` 等 | `DocField.writable` 等属性（如非可写显示“只读”） |
| `<Secret />` / `<Secrets>...</Secrets>` | 机密字段/模式（显示“机密字段”与 schema 机密模式） |
| `<Select>` / 枚举变体 | `DocField.select` / `variants` → “可选值” |
| `<Min>` / `<Max>` | 数值范围 → “范围：min..=max” |
| `<Tip>` / `<Warn>` | 提示/警告文本（`DocI18nText`，支持 `text:` / `i18n:` 前缀） |
| `<Check>` / `<CheckErrorTip>` | 自定义校验函数体与错误提示键 |

真正显示给用户的字段名称与描述来自 `qexed_language` 语言表
（`crates/language/qexed_language/src/locales/zh-CN.json` / `en.json`），键规则：

- `<Name>key</Name>` 本身：字段显示名（如 `日志级别`）；
- `key.desc`：描述模板，支持 `%{default}`、`%{variants}`、`%{x}` 插值；
- `key.<Variant>`：枚举/候选值显示名；
- `key.check_error`：校验错误提示。

示例：

```rust
#[qexed_config::app_config("/", "log")]
#[derive(Debug, Default, Serialize, Deserialize, qexed_doc::Doc)]
pub struct LogConfig {
    /// ```autodoc
    /// <Name>qexed.crates.log.config.LogConfig.level</Name>
    /// <Value name="system">LogLevel::default()</Value>
    /// <Default>Info</Default>
    /// ```
    pub level: LogLevel,
}
```

配套语言表：

```json
{
  "qexed.crates.log.config.LogConfig": "日志",
  "qexed.crates.log.config.LogConfig.level": "日志级别",
  "qexed.crates.log.config.LogConfig.level.desc": "日志级别，默认 %{default}，可选：%{variants}",
  "qexed.crates.log.config.LogConfig.level.Info": "信息"
}
```

新增/修改字段文档：编辑对应配置结构体的 autodoc 块与语言表 JSON，重新生成文档即可。
`qexed_doc::ExportItem::data` 默认 TOML 也会输出到每页末尾的“默认配置”代码块。
