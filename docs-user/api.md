# REST API 参考

agent4 提供完整的 REST API，所有端点均返回 JSON。

---

## 基础信息

| 项目 | 值 |
|:-----|:---|
| Base URL | `http://localhost:8080` |
| Content-Type | `application/json` |

---

## 健康检查

### GET /api/health

```bash
curl http://localhost:8080/api/health
```

```json
{ "status": "ok" }
```

---

## Flow 管理

### GET /api/flows

列出所有 Flow。

```bash
curl http://localhost:8080/api/flows
```

### POST /api/flows

创建 Flow。

```bash
curl -X POST http://localhost:8080/api/flows \
  -H "Content-Type: application/json" \
  -d '{
    "name": "我的问答",
    "description": "一个简单的问答流",
    "nodes": [...],
    "edges": [...]
  }'
```

### GET /api/flows/{id}

获取指定 Flow。

### PUT /api/flows/{id}

更新 Flow。

### DELETE /api/flows/{id}

删除 Flow。

### GET /api/flows/{id}/export

导出 Flow 为 JSON。

### POST /api/flows/import

导入 Flow。

```bash
curl -X POST http://localhost:8080/api/flows/import \
  -H "Content-Type: application/json" \
  -d @exported-flow.json
```

---

## 模板

### GET /api/flows/templates

列出所有内置模板。

```bash
curl http://localhost:8080/api/flows/templates
```

### POST /api/flows/from-template/{name}

从模板创建 Flow。

模板名：`qa` / `code-review` / `search-enhanced` / `translate`

```bash
curl -X POST http://localhost:8080/api/flows/from-template/qa
```

---

## Flow 执行

### POST /api/flows/{id}/execute

执行 Flow（同步）。

```bash
curl -X POST http://localhost:8080/api/flows/{id}/execute \
  -H "Content-Type: application/json" \
  -d '{"input": "你的输入文本"}'
```

```json
{
  "flow_id": "...",
  "execution_id": "...",
  "output": "回答内容",
  "elapsed_ms": 1234,
  "cache_hit": false
}
```

### POST /api/flows/{id}/execute/stream

流式执行 Flow（SSE）。

```bash
curl -X POST http://localhost:8080/api/flows/{id}/execute/stream \
  -H "Content-Type: application/json" \
  -d '{"input": "你的输入文本"}'
```

响应格式（Server-Sent Events）：

```
data: {"type":"token","content":"回"}
data: {"type":"token","content":"答"}
data: {"type":"done","elapsed_ms":1234}
```

### GET /api/flows/{flow_id}/executions/{exec_id}

获取历史执行记录。

---

## 模型管理

### GET /api/models

列出已注册模型。

```bash
curl http://localhost:8080/api/models
```

### POST /api/models

注册新模型。

```bash
curl -X POST http://localhost:8080/api/models \
  -H "Content-Type: application/json" \
  -d '{
    "id": "my-model",
    "name": "My Model",
    "type": "chat",
    "provider": "ollama",
    "base_url": "http://127.0.0.1:11434/v1",
    "model_name": "qwen2.5:7b",
    "tags": ["fast"],
    "priority": 10
  }'
```

### GET /api/models/{id}

获取模型详情。

### DELETE /api/models/{id}

删除模型。

---

## MCTS & FSRS 状态

### GET /api/mcts/tree

获取 MCTS 搜索树状态。

```bash
curl http://localhost:8080/api/mcts/tree
```

### POST /api/mcts/tree

执行 MCTS 操作。

### GET /api/fsrs/stats

获取 FSRS 统计信息。

```bash
curl http://localhost:8080/api/fsrs/stats
```

### GET /api/cache/stats

获取缓存统计。

```bash
curl http://localhost:8080/api/cache/stats
```

```json
{
  "l0_entries": 342,
  "l0_hits": 1280,
  "l0_misses": 890,
  "l1_entries": 1204,
  "l1_hits": 415,
  "l1_misses": 1670,
  "hit_rate": 0.47
}
```

---

## OpenAI 兼容 API

### POST /v1/chat/completions

兼容 OpenAI 的 Chat Completions API，可直接替换 SDK 的 `base_url`。

```bash
curl http://localhost:8080/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{
    "model": "local-llama",
    "messages": [
      {"role": "user", "content": "你好"}
    ],
    "temperature": 0.7,
    "max_tokens": 1024
  }'
```

```json
{
  "id": "chatcmpl-xxx",
  "object": "chat.completion",
  "created": 1700000000,
  "model": "local-llama",
  "choices": [
    {
      "index": 0,
      "message": {
        "role": "assistant",
        "content": "你好！有什么可以帮助你的？"
      },
      "finish_reason": "stop"
    }
  ]
}
```

---

## WebSocket

### /ws

WebSocket 端点，实时推送服务状态：

- MCTS 搜索树更新
- 缓存命中率变化
- FSRS 状态变更

```javascript
const ws = new WebSocket("ws://localhost:8080/ws");
ws.onmessage = (event) => {
  const data = JSON.parse(event.data);
  console.log(data);
};
```

---

## 错误响应

所有错误返回统一格式：

```json
{
  "error": {
    "message": "描述信息",
    "type": "error"
  }
}
```

| HTTP 状态码 | 含义 |
|:-----------|:-----|
| 400 | 请求参数错误 |
| 404 | 资源不存在 |
| 500 | 服务器内部错误 |
| 502 | 模型调用失败 |
