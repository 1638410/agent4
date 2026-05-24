# 🚀 agent4 — 可视化模型连接器

**速度优先架构，FSRS 自生长，MCTS 决策树，多级缓存，并行执行。**

agent4 是一个可视化（拖拽式）工作流引擎，将 LLM 模型、Embedding、缓存、路由器和 MCTS 决策树连接成可执行的 DAG 流水线。

---

## 核心亮点

<div class="grid cards" markdown>

-   :material-rabbit:{ .lg .middle } **速度优先**

    ---

    默认 FAST 模式 3 秒内返回，50%+ 请求零推理命中缓存。需要深度推理时使用 `--deep` 打开完整流水线。

-   :material-brain:{ .lg .middle } **FSRS 自生长**

    ---

    遗忘曲线驱动的自适应系统。缓存自动对齐输入分布热点，节点难度实时追踪，提示词生命周期由检索率动态管理。

-   :material-graph:{ .lg .middle } **MCTS 决策树**

    ---

    蒙特卡洛树搜索可视化，UCB1 探索-利用平衡，FSRS 先验引导扩展方向，WebSocket 实时推送搜索树状态。

-   :material-layers-triple:{ .lg .middle } **多级缓存级联**

    ---

    C0 Ngram 精确哈希 → C0.5 意图归一化 → C1 语义余弦 → 逐级加速，渐进降级。

-   :material-puzzle:{ .lg .middle } **可视化 Flow 编排**

    ---

    13 种节点类型，拖拽式 DAG 构建，模板化复用。内置 4 个生产级模板（Q&A、代码审查、翻译、搜索增强）。

-   :material-api:{ .lg .middle } **OpenAI 兼容 API**

    ---

    提供 `/v1/chat/completions` 端点，可直接替换 OpenAI SDK 的 base_url。

</div>

---

## 快速开始

```bash
# 1. 初始化配置
agent4 init

# 2. 编辑模型配置（指向你的 LLM 服务）
vim config/app.json

# 3. 启动服务
agent4 serve

# 4. 打开浏览器
# http://localhost:8080
```

```bash
# 或者直接命令行问答
agent4 ask "什么是 Rust 的所有权系统？" --verbose
```

---

## 架构一览

```
请求 → Stage-0 (C0/C0.5缓存判定) → Stage-1 (预热) →
       Stage-2 (FAST/DEEP生成) → Stage-3 (后处理) → 响应
```

| 模式 | 时限 | 方向数 | 适用场景 |
|:-----|:----:|:------:|:---------|
| **FAST** (默认) | 3s | 1-2 | 简单问答、翻译、代码片段 |
| **DEEP** (`--deep`) | 30s | 3-4 | 复杂推理、多步分析、代码审查 |

---

## 文档导航

| 章节 | 内容 |
|:-----|:-----|
| [快速开始](quickstart.md) | 5 分钟上手体验 |
| [安装](install.md) | 编译安装 / 容器部署 |
| [CLI 命令](commands.md) | `init` / `serve` / `ask` 详解 |
| [应用配置](config/app.md) | `app.json` 完整配置参考 |
| [Flow 工作流](flows/index.md) | 节点类型、模板、编排 |
| [REST API](api.md) | 完整 API 参考 |
