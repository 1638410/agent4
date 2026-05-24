# CLI 命令

agent4 提供 3 个子命令：

| 命令 | 用途 | 示例 |
|:-----|:-----|:-----|
| `init` | 初始化配置目录 | `agent4 init` |
| `serve` | 启动 HTTP API 服务 | `agent4 serve` |
| `ask` | 单次命令行问答 | `agent4 ask "问题"` |

---

## 全局选项

```bash
agent4 --help
```

```
Dify-like Visual Model Connector with FSRS + MCTS

Usage: agent4 <COMMAND>

Commands:
  init   Initialize the working directory with default configuration
  serve  Start the HTTP API server
  ask    Ask a single question
  help   Print this message or the help of the given subcommand(s)

Options:
  -h, --help  Print help
```

---

## 常用模式

### 从头开始

```bash
agent4 init              # 生成配置文件
# 编辑 config/app.json ...
agent4 serve             # 启动服务
```

### 快速问答

```bash
agent4 ask "Rust 的 borrow checker 是什么？" --verbose
```

### DEEP 推理

```bash
# 对复杂问题使用深度推理模式
agent4 ask "分析这段代码的安全漏洞并提供修复方案" --deep --verbose
```

### 开发调试

```bash
# Release 构建 + 详细日志
RUST_LOG=debug cargo run --release -- serve

# 自定义端口和配置
cargo run --release -- serve --port 9090 --config my-config.json
```

---

## 子命令详情

- [init — 初始化配置](commands/init.md)
- [serve — 启动服务](commands/serve.md)
- [ask — 命令行问答](commands/ask.md)
