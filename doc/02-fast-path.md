# FAST 路径：默认模式（≤3s，覆盖 85% 请求）

> **核心原则：最浅处开始，够了就停。**
> 不传 `--deep` 时，这就是用户的全部体验。

---

## 一、时间线

```
T=0ms     请求到达
          │
T=0-5ms   ┌── 判定层 (Layer 0) ──────────────────┐
          │ L0 Hash → L0.5 意图 → L1 语义 → FSRS │
          │ 命中任一 → 返回 (总耗时 <10ms)          │
          └──────────────────────────────────────┘
          │
T=5-50ms  ┌── 预热层 (Layer 1, 异步不阻塞) ────────┐
          │ · 搜索 Tier-1 预取 (并行 3 源)          │
          │ · KV Prefix 共享前缀 prefill (GPU)      │
          │ · FSRS EMA top-2 方向 prompt 加载       │
          └──────────────────────────────────────┘
          │
T=5ms-1.5s ┌── 生成层: Phase 1a ───────────────────┐
│ GPU 直接回答 (max 80 tokens)            │
│ → CPU 微自评 (15 tokens, ~300ms)        │
│ → D_task < 4.0 → 返回                   │
│    ═══ ~50% of FAST 在此终止 ═══        │
└──────────────────────────────────────┘
│
T=1.5-2.5s ┌── 生成层: Phase 1b-FAST ────────────┐
│ 2 方向并行 (max 100 tokens/dir)         │
          │ KV Prefix 已预热 → 各方向追加 suffix    │
          │ Early Term: 任一 conf > 0.85 → 取最佳   │
          │ → 微自评 → D_task < 4.0 → 本地合成     │
          │    ═══ ~36% of FAST 在此终止 ═══        │
          └──────────────────────────────────────┘
          │
T=2.5-3s ┌── 生成层: Phase 2-FAST ───────────────┐
│ 云端快速 guide (<300 tokens)             │
          │ → 本地合成 → 返回                       │
          │    ═══ ~14% of FAST 在此终止 ═══       │
          └──────────────────────────────────────┘
          │
T=3s      ═══ FAST 模式硬截止 ═══
          返回已有最佳结果 + 🟠 标注
          后台继续优化 (不阻塞用户)
```

---

## 二、Phase 1a：直接回答

```
输入: query
输出: answer (str), micro_rating (1-4)

GPU:  生成回答 (80 tokens, ~800ms @ 100 tok/s)
CPU:  同时 prefill 微自评 prompt → 不等待 GPU 完成
       GPU 完成后 → CPU 微自评 (15 tokens, ~300ms @ 50 tok/s)
       → 更新 t, 计算 D_task

D_task < 4.0 → 🟢 返回 (~50% of FAST 请求)
D_task ≥ 4.0 → 进入 Phase 1b-FAST
```

## 三、Phase 1b-FAST：2 方向快速并行

```
输入: query, 搜索摘要 (已预取)
输出: 最佳方向结果

流程:
  1. KV Prefix 已预热 → copy 到 2 个 GPU slot
  2. 2 方向并行生成 (max 100t/dir):
      方向 0: direct_answer (temperature 0.5)
      方向 1: step_by_step (temperature 0.3)
  3. Early Term: 第一个高置信方向 (conf>0.85) 就停
  4. 取 conf 最高的方向结果
  5. 本地简单合成 (200 tokens)
  6. 返回

搜索注入:
  Tier-1 搜索结果作为 prompt 前缀:
  "已知事实:\n- {摘要1}\n- {摘要2}\n\n{原始问题}"
```

## 四、Phase 5-FAST：简单合成

```
输入: 单方向结果 (或 2 方向合并)
输出: 最终答案

流程:
  1. 格式化输出
  2. 缓存写回 (异步)
  3. FSRS 更新 (异步)
  4. SSE 流式返回
```

## 五、FAST 请求分布

> **基数说明**：以下百分比基数为「进入 FAST 生成层的请求」（即缓存未命中的请求）。占全部请求的比例见 `doc/00-core-architecture.md` §四。

| 阶段 | 占 FAST 请求 | 累计 | 延迟 |
|------|:-----------:|:----:|------|
| Phase 1a 终止 | ~50% | 50% | <1.5s |
| Phase 1b-FAST 终止 | ~36% | 86% | <2.5s |
| Phase 2-FAST 终止 | ~14% | 100% | <3s |

> 换算为全部请求：FAST 占 **~50%** 全部请求（Phase 1a ~25% + Phase 1b ~18% + Phase 2 ~7%）。
> DEEP 占 ~5%，缓存占 ~45%。详见 `doc/00-core-architecture.md` §四。

---

## 六、FAST 模式下的缓存行为

| 缓存操作 | 方式 | 阻塞？ |
|---------|------|:-----:|
| L0 写回 | Hash 直接插入 | ❌ 异步 |
| L0.5 意图归一化 | 聚类更新 | ❌ 异步 |
| L1 语义缓存 | embedding + cosine 索引 | ❌ 异步 |
| FSRS R_cache 更新 | rating → stability 更新 | ❌ 异步 |
| 难度 KNN 插入 | (query_emb, D_task) 存储 | ❌ 异步 |

**全部异步写回，零阻塞主响应路径。**
