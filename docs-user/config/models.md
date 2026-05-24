# 模型配置

agent4 支持注册多种模型类型：Chat（对话）、Embed（嵌入）、Rerank（重排序）、Image（图像）。

---

## 模型定义

```json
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
```

| 字段 | 类型 | 说明 |
|:-----|:----:|:-----|
| `id` | string | 唯一标识符（用于 API 调用） |
| `name` | string | 显示名称 |
| `type` | enum | `chat` / `embed` / `rerank` / `image` |
| `provider` | string | 提供商：`llama.cpp` / `ollama` / `openai` 等 |
| `base_url` | string? | API 基础 URL |
| `api_key` | string? | API 密钥（本地模型可为 null） |
| `model_name` | string? | 模型名称（传给 API 的 model 参数） |
| `tags` | string[] | 标签（用于路由匹配） |
| `priority` | u32 | 优先级（数值越小优先级越高） |

---

## 多模型示例

```json
{
  "models": [
    {
      "id": "fast-local",
      "name": "Qwen 2.5 7B (本地)",
      "type": "chat",
      "provider": "ollama",
      "base_url": "http://127.0.0.1:11434/v1",
      "model_name": "qwen2.5:7b",
      "tags": ["fast", "local"],
      "priority": 10
    },
    {
      "id": "deep-local",
      "name": "Qwen 2.5 32B (本地)",
      "type": "chat",
      "provider": "ollama",
      "base_url": "http://127.0.0.1:11435/v1",
      "model_name": "qwen2.5:32b",
      "tags": ["deep", "local"],
      "priority": 5
    },
    {
      "id": "cloud-gpt",
      "name": "GPT-4o (云端)",
      "type": "chat",
      "provider": "openai",
      "base_url": "https://api.openai.com/v1",
      "api_key": "sk-xxx",
      "model_name": "gpt-4o",
      "tags": ["powerful", "cloud"],
      "priority": 1
    }
  ]
}
```

---

## 通过 API 注册模型

无需重启服务即可动态注册模型：

```bash
curl -X POST http://localhost:8080/api/models \
  -H "Content-Type: application/json" \
  -d '{
    "id": "new-model",
    "name": "New Model",
    "type": "chat",
    "provider": "ollama",
    "base_url": "http://127.0.0.1:11434/v1",
    "model_name": "qwen2.5:7b",
    "tags": ["fast"],
    "priority": 10
  }'
```

查看已注册模型：

```bash
curl http://localhost:8080/api/models
```

---

## 模型路由

agent4 根据 `tags` 自动路由请求到合适的模型：

- 带有 `fast` 标签的模型优先用于 FAST 模式
- 带有 `deep` 标签的模型优先用于 DEEP 模式
- `priority` 数值小的模型优先被选中

Flow 节点可通过 `config.model_id` 显式指定使用哪个模型。
