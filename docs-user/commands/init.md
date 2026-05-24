# init — 初始化配置

在当前目录生成 agent4 所需的完整配置文件结构。

---

## 用法

```bash
agent4 init [OPTIONS]
```

## 选项

| 选项 | 简写 | 默认值 | 说明 |
|:-----|:----:|:------:|:-----|
| `--force` | `-f` | — | 覆盖已存在的文件 |
| `--dir` | `-d` | `.` | 目标根目录 |

---

## 生成的文件

```
<dir>/
├── config/
│   ├── app.json               # 应用主配置（模型、缓存、FSRS、MCTS）
│   └── flows/
│       ├── code-review.json   # 代码审查模板
│       ├── qa.json            # 通用问答模板
│       ├── search-enhanced.json # 搜索增强模板
│       └── translate.json     # 中英互译模板
└── static/                    # 前端静态文件目录
```

## 示例

### 基础用法

```bash
agent4 init
```

输出：

```
agent4 init — scaffold config under .
  create  config/
  create  config/flows/
  create  static/
  create  config/app.json
  create  config/flows/code-review.json
  create  config/flows/qa.json
  create  config/flows/search-enhanced.json
  create  config/flows/translate.json

Done! Start the server with:
  agent4 serve

Or ask a single question:
  agent4 ask "hello"
```

### 指定目录

```bash
agent4 init --dir /opt/my-agent4
```

### 覆盖已有文件

```bash
agent4 init --force
```

## 配置文件说明

生成的 `config/app.json` 包含以下配置段：

| 配置段 | 说明 |
|:-------|:-----|
| `server` | 监听地址、端口、静态文件目录 |
| `models` | 模型列表（初始包含一个 llama.cpp 示例） |
| `cache` | ngram 缓存参数（n=3, TTL, 容量） |
| `fsrs` | FSRS 遗忘曲线参数（19 维权重向量） |
| `mcts` | MCTS 搜索参数（探索常数、最大轮数、深度） |

!!! note
    `init` 不会覆盖已存在的文件（除非 `--force`）。可安全多次运行。
