# 快速开始

5 分钟上手 agent4：初始化 → 配置模型 → 启动服务 → 执行第一条 Flow。

---

## 前置要求

| 依赖 | 版本 | 说明 |
|:-----|:----:|:-----|
| Rust | ≥1.77 | 编译 agent4 |
| LLM 服务 | — | llama.cpp / Ollama / OpenAI 兼容 API |

---

## Step 1：初始化

```bash
# 在当前目录生成配置文件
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
```

!!! tip "覆盖已有文件"
    使用 `--force` 强制覆盖：
    ```bash
    agent4 init --force
    ```
    指定目标目录：
    ```bash
    agent4 init --dir /opt/agent4
    ```

---

## Step 2：配置模型

编辑 `config/app.json`，将 `models` 数组中的模型指向你正在运行的 LLM 服务。

**Ollama 示例：**

```json
{
  "models": [
    {
      "id": "ollama-qwen",
      "name": "Qwen 2.5 via Ollama",
      "type": "chat",
      "provider": "ollama",
      "base_url": "http://127.0.0.1:11434/v1",
      "api_key": null,
      "model_name": "qwen2.5:7b",
      "tags": ["fast", "local"],
      "priority": 10
    }
  ]
}
```

**llama.cpp 示例：**

```json
{
  "models": [
    {
      "id": "local-llama",
      "name": "Local Llama.cpp",
      "type": "chat",
      "provider": "llama.cpp",
      "base_url": "http://127.0.0.1:8081",
      "api_key": null,
      "model_name": "default",
      "tags": ["fast", "local"],
      "priority": 10
    }
  ]
}
```

**OpenAI 兼容 API：**

```json
{
  "models": [
    {
      "id": "openai-gpt4",
      "name": "GPT-4o",
      "type": "chat",
      "provider": "openai",
      "base_url": "https://api.openai.com/v1",
      "api_key": "sk-xxx",
      "model_name": "gpt-4o",
      "tags": ["powerful", "cloud"],
      "priority": 5
    }
  ]
}
```

!!! warning "模型必须可用"
    `agent4 serve` 启动时不会验证模型连通性。请确保模型服务已启动且 URL 可访问。

---

## Step 3：启动服务

```bash
agent4 serve
```

输出：

```
agent4 starting on 0.0.0.0:8080
listening on 0.0.0.0:8080
```

**常用选项：**

```bash
# DEEP 模式（30s 时限）
agent4 serve --deep

# 自定义端口
agent4 serve --port 3000

# 自定义配置路径
agent4 serve --config /path/to/app.json
```

---

## Step 4：命令行问答

无需启动服务，直接单次问答：

```bash
agent4 ask "用 Rust 写一个 HTTP 服务器" --verbose
```

输出：

```
[MODE] FAST (3s)
[STAGE-0] FastGenerate — scenario=qa difficulty=3.2 cold_start=true
[MODEL] calling local-llama …
[MODEL] response received (847 chars)
[回答内容...]
```

!!! info "缓存加速"
    相同问题再次执行时，会命中 ngram 缓存，直接返回（0 推理 token）：
    ```
    [CACHE] Some(C0) HIT — returned
    ```

---

## Step 5：使用 Web UI

打开 `http://localhost:8080`：

1. 点击 **从模板创建** → 选择 `Q&A (通用问答)`
2. 点击 **执行** → 输入问题 → 查看结果
3. 拖拽节点 → 连接边 → 定义你自己的 Flow

---

## 下一步

- [CLI 命令详解](commands.md) — `init` / `serve` / `ask` 全部参数
- [Flow 工作流](flows/index.md) — 13 种节点类型和编排方式
- [REST API](api.md) — 程序化调用 agent4
