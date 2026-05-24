# A* 调度器 & Slot 管理器：模型分配优化

> **参考**：`agent2/docs/architecture.md` §CPU+GPU 双部署 / `ai/agent2/crates/routing/`
> **状态**：[待建] — 当前为设计占位，实现见 `doc/09-roadmap.md` Phase S4

---

## 〇、设计目标

在 GPU/CPU 多引擎环境中，用 A* 算法最小化推理延迟，同时最大化 GPU 利用率。

### GPU 不空转原则

```
                         ┌─ direction_1 (正确性) ── gpu-slot-1
KV Prefix prefill ────>  ├─ direction_2 (性能)   ── gpu-slot-2 (slot 1 复制)
    slot-0               ├─ direction_3 (安全)   ── cpu-fast
                         └─ direction_4 (可读性) ── cpu-fast
```

---

## 一、Slot 状态机

基于 llama-server 的 slot 机制（`llama.cpp/tools/server/server-context.cpp`）：

```
IDLE → PROCESSING_PROMPT → DONE_PROMPT → GENERATING → IDLE
                                                  ↓
                                          copy_state_to(child_slot)
                                                  ↓
                                          child: DONE_PROMPT → GENERATING
```

**核心操作**：

| 操作 | 端点 | 说明 |
|------|------|------|
| 复制 KV Cache | `POST /slots/{id}/copy?dest={N}` | 从父 slot 复制完整 KV cache 到子 slot |
| 擦除 | `POST /slots/{id}/erase` | 清空 slot，回收显存 |
| 查询状态 | `GET /slots` | 查看所有 slot 状态 |

---

## 二、KV Cache Prefix 复用

多方向并行时共享 prefix，只 prefill 一次：

```
  shared prefix = user_query (256 tok) + system (128 tok) + classify (64 tok)
               = 448 tok (一次 prefill)

  direction_1: prefix + scenario_1_prompt (80 tok) → 推理
  direction_2: prefix + scenario_2_prompt (80 tok) → 推理  ← 复用 KV
  direction_3: prefix + scenario_3_prompt (80 tok) → 推理  ← 复用 KV
  direction_4: prefix + scenario_4_prompt (80 tok) → 推理  ← 复用 KV

  不共享: 4 × 528 = 2112 tok prefill
  共享:   448 + 4 × 80 = 768 tok prefill
  节省:   64%
```

**首 token 延迟**（prefill 时间与 token 量成正比，7B-Q4 约 0.5ms/tok）：
- 不共享：2112 × 0.5 = ~1056ms 首 token
- 共享：768 × 0.5 = ~384ms 首 token
- 降幅：~64%

---

## 三、A* 调度算法

### 3.1 目标函数

```
cost(slot, direction) = makespan_ms + monetary_micro_usd × 100000 - affinity_bonus
```

- `makespan_ms`：分配此方向到 slot 后预估的总完成时间
- `monetary_micro_usd`：云端模型调用成本
- `affinity_bonus`：同模型复用时减免 ~150ms（模拟 KV cache 命中）

### 3.2 约束条件

- `context_length`：slot 的 KV cache 不能超过方向 prompt 所需的上下文
- `tag_intersection`：模型 tag 必须全部匹配方向所需 tag（如 `[reasoning, math]`）
- `runtime_required`：方向可能要求特定 runtime（如 `gpu` / `cpu` / `cloud`）

### 3.3 搜索策略

- 启发式：CPM 关键路径法 + 乐观最小成本
- 分支因子：约 3-5（每方向最多候选 slot 数）
- 深度：方向数 ≤ 4 → 搜索规模 ≤ 5^4 = 625 节点，A* 毫秒级完成

---

## 四、模型路由表

| 模型 | Runtime | Tags | 并发能力 | 角色 |
|------|---------|------|:------:|------|
| `local-gpu-main` | GPU | `reasoning`, `math`, `code` | 2 slots | Phase 1b 方向推理 |
| `local-cpu-fast` | CPU | `classify`, `fast`, `general` | 4 slots | Phase 1a 直答 + Self-Check |
| `local-cpu-backup` | CPU | `synthesize`, `compress` | 2 slots | Phase 5 合成 |
| `cloud-deepseek` | Cloud | `deep`, `verify`, `specialist` | 10 | Phase 2+4 云端 |

**请求路由约定**：

| 路由键 | 含义 |
|--------|------|
| `"agent"` | 完整渐进式 Phase 流程 |
| `"agent:quick"` | Phase 0-2 后终止（禁用 Phase 4） |
| `"cloud:{id}"` | 直接透传云端模型 |
| `"local:{id}"` | 直接透传本地模型 |

---

## 五、多方向并发分配示例

```
Phase 1b-DEEP (4 方向):

  slot 0: prefill shared prefix → copy
    ├─ slot 1: direction_1 (正确性)   ── local-gpu-main
    ├─ slot 2: direction_2 (性能)     ── local-gpu-main  (KV cache 复用)
    ├─ slot 3: direction_3 (安全)     ── local-cpu-fast
    └─ slot 4: direction_4 (可读性)   ── local-cpu-fast

  GPU capacity: 2 → slot 1 + slot 2 并行 → slot 1 完成后 slot 3 可能迁移到 GPU
  Early Term: 任一方向 confidence > 0.85 → 取消剩余 slot
```

---

## 六、代码位置

- **外部参考实现**: `ai/agent2/crates/routing/` — scheduler + cost + layers
- **agent4 模块**: `src/routing/` — [待建]，见 `doc/09-roadmap.md` Phase S4

---

## 七、版本记录

- **首次草案**：2026-05-21 — 基于 agent2 设计
- **下一版**：补充 slot 容量动态管理 + 亲和性矩阵 + 降级策略
