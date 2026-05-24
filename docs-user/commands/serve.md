# serve — 启动 HTTP 服务

启动 agent4 API 服务器，提供 REST API 和 WebSocket 端点。

---

## 用法

```bash
agent4 serve [OPTIONS]
```

## 选项

| 选项 | 简写 | 默认值 | 说明 |
|:-----|:----:|:------:|:-----|
| `--deep` | — | — | 启用 DEEP 模式（30s 时限替代 3s） |
| `--config` | `-c` | `config/app.json` | 配置文件路径 |
| `--port` | `-P` | `0`（使用配置值） | 监听端口（覆盖配置文件） |
| `--host` | `-H` | — | 监听地址（覆盖配置文件） |

---

## 示例

### 基础启动

```bash
agent4 serve
```

输出：

```
agent4 starting on 0.0.0.0:8080
listening on 0.0.0.0:8080
```

### DEEP 模式

```bash
agent4 serve --deep
```

输出：

```
server starting in DEEP mode (30s deadline)
agent4 starting on 0.0.0.0:8080
```

!!! info "DEEP vs FAST"
    - **FAST**（默认）：3 秒硬时限，1-2 个推理方向，适合 85% 的日常请求
    - **DEEP**：30 秒硬时限，3-4 个推理方向 + 交叉讨论 + 深度求解

### 自定义端口和地址

```bash
agent4 serve --port 3000 --host 127.0.0.1
```

### 自定义配置文件

```bash
agent4 serve --config /etc/agent4/production.json
```

---

## 启动后的端点

| 端点 | 方法 | 说明 |
|:-----|:----:|:-----|
| `/` | GET | Web UI 前端 |
| `/api/health` | GET | 健康检查 |
| `/api/flows` | GET/POST | Flow 列表 / 创建 |
| `/api/flows/{id}` | GET/PUT/DELETE | Flow CRUD |
| `/api/flows/{id}/execute` | POST | 执行 Flow |
| `/api/flows/{id}/execute/stream` | POST | 流式执行 Flow |
| `/api/flows/templates` | GET | 列出模板 |
| `/api/models` | GET/POST | 模型列表 / 注册 |
| `/api/mcts/tree` | GET | MCTS 搜索树状态 |
| `/api/fsrs/stats` | GET | FSRS 统计信息 |
| `/api/cache/stats` | GET | 缓存命中率统计 |
| `/v1/chat/completions` | POST | OpenAI 兼容 API |
| `/ws` | GET | WebSocket 实时推送 |

---

## 环境变量

```bash
# 开启详细日志
RUST_LOG=debug agent4 serve

# 只看 agent4 的日志
RUST_LOG=agent4=debug agent4 serve
```
