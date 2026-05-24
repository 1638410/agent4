# 双引擎流水线：GPU 推理 + CPU 评估重叠

> **GPU 不空转，CPU 不等待。** 流水线重叠让两套硬件同时工作。

---

## 〇、硬件假设

本文件中的吞吐量数字基于以下硬件假设（应标注在具体部署配置中）：

| 引擎 | 规格 | 典型吞吐 (batch=1) | 说明 |
|------|------|:------------------:|------|
| GPU | 7B-Q4 (RTX 4090 等效) | ~80-120 tok/s | 实际值，非 25 tok/s |
| CPU | 1.5B-Q8 (现代多核) | ~40-60 tok/s | 实际值，非 15 tok/s |

> **注意**：下文部分时间估算中若出现 `25 tok/s` 和 `15 tok/s`，那是保守估算的占位值。
> 以此为基准时：200 tokens 需 ~2s（非 200ms）；15 tokens 需 ~300ms（非 20ms）；
> 200 tokens draft 需 ~5s（非 13ms）。实现时请以实际硬件实测为准。

---

## 一、任务分配

```
┌─────────────────────────────────────────────────────┐
│  GPU 引擎 (7B-Q4, ~100 tok/s)                       │
│  时间片 1: KV Prefix prefill (共享前缀)              │
│  时间片 2: Phase 1a 直接回答 (200 tokens)            │
│  时间片 3: Phase 1b 方向并行 (2-4 slot)             │
│  时间片 4: Phase 5 合成 (300 tokens)                 │
│  空闲时: 预热下一场景的 KV Prefix                     │
│  空闲时: 刷新 FSRS 标记即将过期的缓存                 │
└─────────────────────────────────────────────────────┘

┌─────────────────────────────────────────────────────┐
│  CPU 引擎 (1.5B-Q8, ~50 tok/s)                      │
│  与 GPU 并行:                                        │
│  ├─ 微自评 (15 tokens, ~300ms)                       │
│  ├─ AutoThink 回退分类 (低置信时)                     │
│  ├─ Embedding 计算 (BERT, <10ms)                     │
│  ├─ 搜索结果摘要压缩 (50 tokens, ~1s)                │
│  └─ 缓存刷新推理 (后台, 低优先级)                     │
│  投机解码 (--deep 模式):                              │
│  CPU draft 200 tokens → GPU verify                   │
└─────────────────────────────────────────────────────┘
```

## 二、流水线重叠

```rust
impl PipelineExecutor {
    /// Phase 1a: GPU 回答 + CPU 微自评重叠
    async fn phase_1a(query) -> PhaseResult {
        // GPU: 生成回答
        let gpu_handle = self.gpu.chat_controlled(query, &DIRECT_ANSWER);

        // CPU: 同时准备微自评 prompt (不阻塞)
        let cpu_prefill = self.cpu.prefill(MICRO_CHECK_PROMPT);

        // 等待 GPU 完成
        let answer = gpu_handle.await?;
        cpu_prefill.await?;  // CPU 早已完成

        // CPU: 微自评 (GPU 空出，可预热下一阶段)
        let micro = self.cpu.micro_evaluate(&answer, query).await?;

        // GPU: 立即预热 Phase 1b 的 KV Prefix
        let preheat = self.gpu.prefill_prefix(SHARED_PREFIX);

        PhaseResult { answer, micro, preheat }
    }

    /// Phase 1b-FAST: 方向并行 + 流水线 Early Term
    async fn phase_1b_fast(query, n_dirs) -> PhaseResult {
        // KV Prefix 已预热 → copy 到各 slot
        self.gpu.copy_kv_to_slots(n_dirs);

        let handles: FuturesUnordered = directions.iter()
            .take(n_dirs)
            .map(|d| self.gpu.generate_on_slot(d, max_tokens))
            .collect();

        let mut best = None;

        // 流式 Early Term: 完成一个方向立刻评估，不等待其他
        while let Some(result) = handles.next().await {
            // CPU 微自评 (与 GPU 下一方向生成重叠)
            let check = self.cpu.micro_evaluate(&result, query).await;

            if check.confidence > 0.85 {
                handles.abort_all();
                best = Some(result);
                break;
            }

            if check.confidence > best_conf { best = Some(result); }

            // 时间预算检查
            if self.budget.remaining() < 500ms { handles.abort_all(); break; }
        }

        PhaseResult { answer: best, .. }
    }
}
```

## 三、KV Prefix 预热

> **参考**：`agent2/docs/architecture.md` §KV Cache Prefix 复用 / `llama.cpp/tools/server/server-context.cpp`

### 3.1 Slot 状态机

基于 llama-server 原生 slot 机制：

```
IDLE → PROCESSING_PROMPT → DONE_PROMPT → GENERATING → IDLE
                                                  ↓
                                          copy_state_to(child_slot)
                                                  ↓
                                          child: DONE_PROMPT → GENERATING
```

**核心 API**（llama-server HTTP 端点）：

| 端点 | 用途 |
|------|------|
| `GET /slots` | 查看所有 slot 状态 |
| `POST /slots/{id}/copy?dest={N}` | 复制 slot `id` 的 KV cache 到 slot `N` |
| `POST /slots/{id}/save` | 保存 slot 状态到文件 |
| `POST /slots/{id}/restore` | 从文件恢复 slot 状态 |
| `POST /slots/{id}/erase` | 清空 slot KV cache |
| `POST /slots/{id}/action` | 执行 slot 操作 |

### 3.2 KV Cache Prefix 复用流程

```
Step 1 — Prefill 共享前缀 (Slot 0, parent):
  POST /v1/chat/completions
  {
    "messages": [{"role": "user", "content": "<shared_prefix 448 tok>"}],
    "n_predict": 1,           ← 只 prefill, 不生成
    "cache_prompt": true,
    "id_slot": 0
  }
  → 轮询 GET /slots/0 直到 state == "done_prompt"

Step 2 — 复制 KV cache 到子 slot:
  POST /slots/0/copy?dest=1     → Slot 1 获得 prefix KV cache
  POST /slots/0/copy?dest=2     → Slot 2 获得 prefix KV cache

Step 3 — 各方向独立推理 (并行):
  Slot 1: POST /v1/chat/completions
    { "messages": [{"role": "user", "content": "<direction_1 suffix 80 tok>"}],
      "id_slot": 1, "cache_prompt": true, "max_tokens": 100 }
  Slot 2: 同上, suffix direction_2, id_slot=2
```

### 3.3 节省量

```
请求 A 进入:
  Phase 1a: GPU slot 0 生成
  同时: slot 1 prefill 共享前缀 (Phase 1b 方向 prompt 共享部分)

请求 A 的 Phase 1b:
  slot 1 的 KV Prefix 已 ready → 直接追加方向后缀
  省掉 prefill -> 减少 ~64% 首 token 时间

请求 A 完成后:
  后台将 slot 0 的 KV Prefix 标记为"预热池"
  请求 B 如果和 A 场景相同 → 直接复用
```

### 3.4 llama-server 启动参数

```bash
llama-server \
  -m models/qwopus-2b-q8.gguf \
  -np 4 \                 # 4 个并行 slot (对应 4 方向)
  --kv-unified \           # 统一 KV 缓冲池 (slot 间共享内存)
  --cont-batching \        # 连续批处理 (prompt + generation 混合 decode)
  --cache-prompt on \      # 启用 prefix 缓存匹配
  --ctx-size 4096 \        # 总上下文大小
  -ngl 99                  # GPU 层数 (0 = CPU only)
```

## 四、投机解码 (仅 --deep)

```
CPU: 快速 draft 200 tokens (1.5B Q8, ~50 tok/s)
GPU: 并行 verify (7B Q4, ~100 tok/s)

   timeline (基于真实硬件吞吐 ~100/50 tok/s):
   CPU:  ████████████→ draft 200 tokens (~4s)
   GPU:  ████████████████████████████████████→ verify 200 tokens (~2s)
                                                     ~~~~~~~~
                                           accept → 节省 ~2s (GPU verify 替代 GPU generate)
                                           reject → 重新生成 (代价 ~2s)
```
