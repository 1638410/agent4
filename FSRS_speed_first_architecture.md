# FSRS 极速架构：30 秒内端到端生成

> ⚠️ **本文档是早期设计稿。** 实际实现已演进，部分伪代码与当前代码不一致：
> - `predict()` 签名已变更（增加了 `estimated_difficulty` 参数，改为同步方法）
> - `FsrsPreheater` 未作为独立 struct 实现
> - 时间/吞吐量数字请以 `doc/` 目录下的正式文档为准
>
> 核心原则和架构思路仍然有效，但具体 API 和数值请参考 `doc/00-core-architecture.md`。

> **核心原则：速度是默认，质量是选项。**
> 最长路径需要 `--deep` 参数才能打开。
> FSRS + 缓存是第一加速器，推理是最后手段。
> 全流程分时优化：判定 → 生成 → 后处理，每一毫秒都要争。
>
> **⚠️ 时间目标已更新**：本文档为原始设计稿。当前精炼目标见 `doc/00-core-architecture.md` 和 `doc/05-time-budget.md`：
> - **FAST 硬截止**：3s（本文档原目标 10s）
> - **DEEP 硬截止**：30s（本文档原目标 30-120s）
> 下文时间线以原始设计为准，实现时请以 doc/ 为准。

---

## 零、速度目标与基准

### 基准对比

> ⚠️ 以下为原始设计目标。当前精炼目标：FAST ≤3s, DEEP ≤30s。见 `doc/00-core-architecture.md`。

| 场景 | 旧方案 (10 tok/s 本地) | 原始目标 | 当前目标 (doc/) | 加速比 |
|------|:---------------------:|:---------:|:---------------:|:------:|
| 缓存命中 | 1-3s (仍需推理) | **<50ms** | **<10ms** | 60x |
| 简单问题 (1a) | 5-10s | **<3s** | **<1.5s** | 3x |
| 中等问题 (1b) | 15-30s | **<10s** | **<3s** | 3x |
| 复杂问题 (含云) | 30-60s | **<25s** | **<30s** | 2x |
| 深度问题 (`--deep`) | 无上限 | **30-120s** | **≤30s** | N/A |

### 30 秒硬预算分配

> ⚠️ 以下为原始预算分配。当前精炼分配见 `doc/05-time-budget.md`（FAST 3s / DEEP 30s）。

```
总预算: 30,000ms (硬上限，超时截断返回已有最佳结果)

默认模式 (FAST) — 原始目标 <10s, 当前精炼 ≤3s:
  判定层:    0-50ms    (缓存+规则，零推理)
  生成层:    50-8000ms (本地推理，Early Term)
  后处理层:  8000-8500ms (格式化+缓存写回)
  ─────────────────────
  原始预估:  <10s (~50% 请求, 见 doc/00-core-architecture.md §四)
  当前目标:  ≤3s (见 doc/05-time-budget.md)

--deep 模式 — 原始目标 30-120s, 当前精炼 ≤30s:
  判定层:    0-50ms
  预热层:    50-500ms   (FSRS 预测+搜索预取)
  生成层:    500-25000ms (多方向+云端)
  后处理层:  25000-30000ms (合成+质量标注)
```

---

## 一、架构总览：四层漏斗

```
请求进入
  │
  ▼
┌──────────────────────────────────────────────────────┐
│  Layer 0: 零推理判定层 (0-5ms)                        │
│  ┌─────────┐ ┌──────────┐ ┌───────────┐ ┌─────────┐ │
│  │L0 Hash  │→│L1 语义   │→│FSRS 预判  │→│规则引擎 │ │
│  │精确匹配 │ │cos>0.92  │ │R_cache   │ │AutoThink│ │
│  └─────────┘ └──────────┘ └───────────┘ └─────────┘ │
│  命中任一 → 直接返回 (0 推理 token)                    │
│  FSRS 预判"简单" → 跳到 Layer 2 快速生成              │
│  FSRS 预判"难" → 进入 Layer 1 预热                    │
└──────────────────────┬───────────────────────────────┘
                       │ 未命中 + FSRS 判定需要推理
                       ▼
┌──────────────────────────────────────────────────────┐
│  Layer 1: 预热层 (5-500ms, 与 Layer 2 并行)           │
│  ┌──────────────┐ ┌──────────────┐ ┌──────────────┐ │
│  │FSRS 预取方向 │ │搜索预取 Tier1│ │KV Prefix 预热│ │
│  │EMA top-2方向 │ │3条摘要<200t  │ │共享前缀prefill│ │
│  └──────────────┘ └──────────────┘ └──────────────┘ │
│  全部异步，不阻塞 Layer 2                              │
└──────────────────────┬───────────────────────────────┘
                       │
                       ▼
┌──────────────────────────────────────────────────────┐
│  Layer 2: 生成层 (50ms-25s, 分时预算)                  │
│                                                       │
│  ┌─ FAST 路径 (默认) ──────────────────────────────┐ │
│  │ Phase 1a: 单次直接回答 (max 200 tokens)          │ │
│  │   → 微自评 (15 tokens, CPU)                      │ │
│  │   → D_task < 4.0 → 返回  [80% 请求在此终止]     │ │
│  │                                                   │ │
│  │ Phase 1b-FAST: 2方向并行 (max 150 tokens/dir)    │ │
│  │   → Early Term: 任一方向 conf>0.85 → 取最佳返回  │ │
│  │   → 微自评 → D_task < 4.0 → 返回                │ │
│  │                                                   │ │
│  │ Phase 2-FAST: 云端快速验证 (仅 guide, <500t)     │ │
│  │   → 本地合成 → 返回                              │ │
│  └──────────────────────────────────────────────────┘ │
│                                                       │
│  ┌─ DEEP 路径 (--deep 参数) ───────────────────────┐ │
│  │ Phase 1b-DEEP: 4方向 + KV Prefix 复用            │ │
│  │ Phase 1c: 分支对战 + 交叉讨论                     │ │
│  │ Phase 2-DEEP: 云端教练 + 双模型审核               │ │
│  │ Phase 3: FSRS 权重收敛 + 提示词演化               │ │
│  │ Phase 4: 云端深度求解                             │ │
│  │ Phase 5: 完整合成 + SelfCheck 标注                │ │
│  └──────────────────────────────────────────────────┘ │
└──────────────────────┬───────────────────────────────┘
                       │
                       ▼
┌──────────────────────────────────────────────────────┐
│  Layer 3: 后处理层 (1-500ms)                          │
│  ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌─────────┐ │
│  │格式化    │ │缓存写回  │ │FSRS 更新 │ │流式输出 │ │
│  │<1ms      │ │L0+L1异步 │ │异步      │ │SSE 首字节│ │
│  └──────────┘ └──────────┘ └──────────┘ └─────────┘ │
└──────────────────────────────────────────────────────┘
```

---

## 二、FSRS 极限加速：从"调度器"升级为"预言机"

### 2.1 FSRS 预言机：在推理之前就知道答案

传统 FSRS 只做缓存淘汰。本架构让 FSRS 成为**零推理判定引擎**：

```rust
/// FSRS Oracle: 零推理预判
struct FsrsOracle {
    // ━━━ 缓存可回忆性 ━━━
    // R_cache = 0.9^(elapsed / stability_cache)
    // 如果 R_cache > 0.95 → 几乎确定缓存答案仍然有效
    cache_retrievability: HashMap<CacheKey, FsrsState>,

    // ━━━ 场景可预测性 ━━━
    // 每个场景类型的"可缓存率"统计
    // code_review 可缓存率 85% → 大概率命中
    // creative_writing 可缓存率 15% → 别等缓存，直接推理
    scenario_cacheability: HashMap<String, CacheStats>,

    // ━━━ 方向预排序 ━━━
    // EMA 全局先验 → 预测哪个方向最可能成功
    // 不需要推理来选方向，FSRS 历史已经告诉了我们
    direction_prior: EmaPriorTable,

    // ━━━ 难度预判 ━━━
    // 基于查询 embedding 的 KNN 难度估计
    // 找到最相似的 5 个历史查询 → 取其 D_task 中位数
    difficulty_knn: VectorDB,  // 存储 (query_emb, final_D_task) 对
}

impl FsrsOracle {
    /// 核心方法：零推理预判
    /// 返回 (action, estimated_time_ms)
    async fn predict(&self, query: &str, query_emb: &[f32]) -> PredictedAction {
        // Step 1: L0 精确匹配 (<0.1ms)
        if let Some(cached) = self.l0_get(query) {
            return PredictedAction::ReturnCached(cached, 0);
        }

        // Step 2: L1 语义匹配 (<5ms, embedding cosine)
        if let Some((similarity, cached)) = self.l1_get(query_emb) {
            let r = self.cache_retrievability.get(&cached.key)
                .map(|s| s.retrievability())
                .unwrap_or(0.5);

            // FSRS 判定：缓存答案仍然有效
            if similarity > 0.92 && r > 0.9 {
                return PredictedAction::ReturnCached(cached, 5);
            }

            // FSRS 判定：缓存可能过期但可作参考
            if similarity > 0.85 && r > 0.7 {
                return PredictedAction::FastGenerateWithHint(cached, 50);
            }
        }

        // Step 3: KNN 难度预判 (<2ms)
        let estimated_d = self.estimate_difficulty_knn(query_emb);

        // Step 4: 场景可缓存率预判 (<1ms)
        let scenario = AutoThink::classify_rule(query);  // 规则引擎，零推理
        let cacheability = self.scenario_cacheability
            .get(&scenario)
            .map(|s| s.cache_hit_rate)
            .unwrap_or(0.3);

        // Step 5: 综合决策
        match (estimated_d, cacheability) {
            (d, _) if d < 3.0  => PredictedAction::FastGenerate(200),   // 简单，直接答
            (d, c) if d < 5.0 && c > 0.6 => PredictedAction::FastGenerateWithSearch(500),
            (d, _) if d < 6.0  => PredictedAction::MultiDirection(2, 800),  // 2方向
            (d, _) if d < 8.0  => PredictedAction::MultiDirection(3, 2000), // 3方向+搜索
            _                  => PredictedAction::DeepPath(5000),       // 需要 --deep
        }
    }

    /// KNN 难度估计：找最相似的 5 个历史查询
    fn estimate_difficulty_knn(&self, query_emb: &[f32]) -> f32 {
        let neighbors = self.difficulty_knn.search(query_emb, 5);
        if neighbors.is_empty() {
            return 5.0;  // 未知 → 中等难度
        }
        // 加权平均，距离越近权重越大
        let total_weight: f32 = neighbors.iter()
            .map(|n| 1.0 / (n.distance + 0.01))
            .sum();
        let weighted_d: f32 = neighbors.iter()
            .map(|n| n.final_d_task / (n.distance + 0.01))
            .sum::<f32>();
        weighted_d / total_weight
    }
}

enum PredictedAction {
    ReturnCached(CachedResult, u32),           // ms
    FastGenerate(u32),                          // max_tokens
    FastGenerateWithHint(CachedResult, u32),    // 缓存作参考
    FastGenerateWithSearch(u32),                // +搜索
    MultiDirection(usize, u32),                 // (方向数, 总token预算)
    DeepPath(u32),                              // 需要 --deep 标志
}
```

### 2.2 FSRS 缓存预热：在用户提问之前就准备好

```rust
/// FSRS 预热器：利用用户行为模式预测下一个请求
struct FsrsPreheater {
    // 用户会话模式：上一个问题 → 下一个问题的转移概率
    transition_matrix: HashMap<ScenarioType, Vec<(ScenarioType, f32)>>,

    // 预热队列：后台异步执行
    preheat_rx: mpsc::Receiver<PreheatTask>,
}

impl FsrsPreheater {
    /// 在当前请求完成后，预测并预热下一个可能的请求
    async fn on_request_complete(&self, scenario: &ScenarioType, result: &str) {
        // 1. 查转移概率：这个场景后，用户通常会问什么？
        if let Some(transitions) = self.transition_matrix.get(scenario) {
            for (next_scenario, prob) in transitions {
                if *prob > 0.3 {
                    // 概率 > 30% → 值得预热
                    self.preheat(PreheatTask::WarmCache(next_scenario.clone()));
                }
            }
        }

        // 2. FSRS R 值衰减检查：哪些缓存即将过期？
        //    R 即将跌破阈值 → 主动刷新（后台轻量推理更新缓存）
        let expiring = self.cache_retrievability.find_expiring(threshold: 0.15);
        for key in expiring {
            self.preheat(PreheatTask::RefreshCache(key));
        }

        // 3. 方向权重预热：根据 EMA 先验，预加载最可能的方向 prompt
        let top_dirs = self.direction_prior.top_n(scenario, 2);
        for dir in top_dirs {
            self.preheat(PreheatTask::WarmDirection(dir));
        }
    }

    /// 后台预热执行器
    async fn run_preheater(&self, gpu: &GpuEngine, cpu: &CpuEngine) {
        while let Some(task) = self.preheat_rx.recv().await {
            match task {
                PreheatTask::WarmCache(scenario) => {
                    // 预取场景相关的 L2 缓存到 L1
                    // 预加载场景的 prompt 模板
                }
                PreheatTask::RefreshCache(key) => {
                    // 用 CPU 引擎轻量刷新即将过期的缓存
                    // 不占用 GPU 资源
                }
                PreheatTask::WarmDirection(dir) => {
                    // 预填充方向的 KV Prefix 到 GPU slot
                    // 下次请求直接追加 suffix，省 64% prefill
                }
            }
        }
    }
}
```

### 2.3 FSRS 意图归一化缓存：同一意图不同表述，一次推理

> **设计深化**：`doc/12-fsrs-cache-clustering.md` 将此处的「意图归一化」升级为完整的
> FSRS 缓存聚类体系——将每个意图聚类视为一个「虚拟题目」，
> 用遗忘曲线（S/D/R）驱动缓存淘汰，实现分布自适应对齐。

```rust
/// 意图归一化：将语义等价的查询映射到同一缓存键
struct IntentNormalizer {
    // 聚类中心：每个聚类代表一个"意图"
    clusters: Vec<IntentCluster>,
    // 聚类 → 缓存答案映射
    cluster_cache: HashMap<ClusterId, CachedResult>,
}

struct IntentCluster {
    center_emb: Vec<f32>,       // 聚类中心 embedding
    radius: f32,                // 聚类半径 (cosine distance)
    representative_query: String,
    fsrs_state: FsrsState,      // 整个聚类的 FSRS 状态
    sample_count: u32,
}

impl IntentNormalizer {
    /// 归一化查询意图
    fn normalize(&self, query_emb: &[f32]) -> Option<ClusterId> {
        // 找最近的聚类中心
        let mut best: Option<(ClusterId, f32)> = None;
        for (i, cluster) in self.clusters.iter().enumerate() {
            let sim = cosine(query_emb, &cluster.center_emb);
            if sim > cluster.radius && best.map_or(true, |b| sim > b.1) {
                best = Some((i, sim));
            }
        }

        // FSRS 判定：这个聚类的缓存是否仍然有效？
        if let Some((id, sim)) = best {
            let r = self.clusters[id].fsrs_state.retrievability();
            if sim > 0.90 && r > 0.85 {
                return Some(id);  // 命中归一化缓存
            }
        }
        None
    }

    /// 新查询加入聚类或创建新聚类
    fn update(&mut self, query_emb: &[f32], result: &str, d_task: f32) {
        if let Some(cluster) = self.find_nearest_cluster(query_emb) {
            if cosine(query_emb, &cluster.center_emb) > 0.88 {
                // 加入现有聚类，更新中心
                cluster.center_emb = ema_update(&cluster.center_emb, query_emb, 0.1);
                cluster.sample_count += 1;
                // FSRS 更新：这个意图又被验证了
                cluster.fsrs_state.update(rating_from_d_task(d_task));
                return;
            }
        }
        // 创建新聚类
        self.clusters.push(IntentCluster {
            center_emb: query_emb.to_vec(),
            radius: 0.88,
            representative_query: query.to_string(),
            fsrs_state: FsrsState::new(d_task),
            sample_count: 1,
        });
    }
}
```

---

## 三、全流程分时优化

### 3.1 时间线：FAST 模式（默认）

```
T=0ms     请求到达
          │
T=0-0.1ms │ L0 Hash 查找 (DashMap O(1))
          │ 命中 → 直接返回 (总耗时 <1ms)
          │
T=0-5ms   │ L1 语义查找 (embedding cosine top-3)
          │ FSRS R_cache 判定
          │ 命中 + R>0.9 → 返回 (总耗时 <5ms)
          │
T=0-5ms   │ AutoThink 规则分类 (零推理)
          │ FSRS KNN 难度预判
          │ 意图归一化缓存查找
          │ 归一化命中 → 返回 (总耗时 <5ms)
          │
T=5ms     │ ═══ 判定层结束，需要推理 ═══
          │
T=5-50ms  │ 异步预热 (不阻塞):
          │ ├─ 搜索 Tier-1 预取 (并行)
          │ ├─ KV Prefix 共享前缀 prefill (GPU slot 0)
          │ └─ FSRS EMA top-2 方向 prompt 加载
          │
T=5ms     │ ═══ 生成层开始 ═══
          │
T=5-50ms  │ Phase 1a: GPU 直接回答 (max 200 tokens)
          │ 同时: CPU 微自评准备 (prefill 微自评 prompt)
          │
T=50ms    │ GPU 1a 完成 → CPU 微自评 (15 tokens, ~15ms)
          │ D_task < 4.0 → 返回
          │ ═══ 80% 请求在此终止，总耗时 <100ms ═══
          │
T=50-500ms│ Phase 1b-FAST: 2方向并行
          │ KV Prefix 已预热 → 各方向追加 suffix
          │ 搜索结果已预取 → 注入方向 prompt
          │ Early Term: 任一 conf>0.85 → 取最佳
          │
T=500ms   │ 2方向完成 → CPU 微自评
          │ D_task < 4.0 → 本地合成 → 返回
          │ ═══ 15% 请求在此终止，总耗时 <1s ═══
          │
T=0.5-3s  │ Phase 2-FAST: 云端快速 guide (<500 tokens)
          │ 本地合成 → 返回
          │ ═══ 4% 请求在此终止，总耗时 <3s ═══
          │
T=3s      │ ═══ FAST 模式硬截止 ═══
          │ 返回已有最佳结果 + 🟠 标注
          │ 后台继续优化 (不阻塞用户)
```

### 3.2 时间线：DEEP 模式（`--deep` 参数）

```
T=0-5ms     同 FAST 判定层
T=5-500ms   同 FAST 预热层 (但预热 4 方向 + Tier-2 搜索)
T=5ms-8s    Phase 1a + 1b-DEEP (4方向 + KV Prefix)
T=8s-12s    Phase 1c (分支对战 + 交叉讨论)
T=12s-18s   Phase 2-DEEP (云端教练 + 双模型审核)
T=18s-20s   Phase 3 (FSRS 权重收敛)
T=20s-25s   Phase 4 (云端深度求解, 如 D_task>7)
T=25s-30s   Phase 5 (完整合成 + SelfCheck)
T=30s       硬截止，返回已有最佳结果
```

### 3.3 分时预算控制器

```rust
/// 硬时钟预算控制器
struct TimeBudget {
    start: Instant,
    mode: ExecutionMode,
    /// 各 Phase 的已用时间
    phase_times: HashMap<Phase, Duration>,
}

#[derive(Clone, Copy)]
enum ExecutionMode {
    Fast { deadline: Duration },    // 默认 3s
    Deep { deadline: Duration },    // 默认 30s
}

impl TimeBudget {
    fn remaining(&self) -> Duration {
        let deadline = match self.mode {
            ExecutionMode::Fast { deadline } => deadline,
            ExecutionMode::Deep { deadline } => deadline,
        };
        deadline.saturating_sub(self.start.elapsed())
    }

    /// 某个 Phase 是否还有时间执行？
    fn can_execute(&self, phase: Phase, estimated_ms: u64) -> bool {
        self.remaining() > Duration::from_millis(estimated_ms)
    }

    /// 获取当前应使用的方向数（根据剩余时间动态调整）
    fn direction_count(&self) -> usize {
        let remaining = self.remaining().as_millis() as u64;
        match remaining {
            0..=500 => 1,     // 只够1个方向
            501..=2000 => 2,  // 2方向
            2001..=8000 => 3, // 3方向
            _ => 4,           // 4方向 (需要 --deep)
        }
    }

    /// 获取当前应使用的 max_tokens（根据剩余时间动态调整）
    fn max_tokens_for_direction(&self, tps: f32) -> u32 {
        let remaining_ms = self.remaining().as_millis() as f32;
        // 留 20% 时间给后处理
        let gen_time_ms = remaining_ms * 0.8;
        // tokens = time * tps
        let tokens = (gen_time_ms / 1000.0 * tps) as u32;
        tokens.clamp(50, 500)  // 最少 50，最多 500
    }
}
```

---

## 四、双引擎分时协作：GPU 不空转

### 4.1 GPU/CPU 任务分配

```
┌─────────────────────────────────────────────────────┐
│  GPU 引擎 (7B-Q4, ~25 tok/s)                        │
│                                                      │
│  时间片 1: KV Prefix prefill (共享前缀)               │
│  时间片 2: Phase 1a 直接回答 (200 tokens)             │
│  时间片 3: Phase 1b 方向并行 (2-4 slot)              │
│  时间片 4: Phase 5 合成 (300 tokens)                  │
│                                                      │
│  空闲时: 预热下一场景的 KV Prefix                     │
│  空闲时: 刷新 FSRS 标记即将过期的缓存                 │
└─────────────────────────────────────────────────────┘

┌─────────────────────────────────────────────────────┐
│  CPU 引擎 (1.5B-Q8, ~15 tok/s)                      │
│                                                      │
│  与 GPU 并行:                                        │
│  ├─ 微自评 (15 tokens, <20ms)                        │
│  ├─ AutoThink 回退分类 (低置信时)                     │
│  ├─ Embedding 计算 (BERT, <10ms)                     │
│  ├─ 搜索结果摘要压缩 (50 tokens)                     │
│  └─ 缓存刷新推理 (后台, 低优先级)                     │
│                                                      │
│  投机解码 (--deep 模式):                              │
│  CPU draft 200 tokens → GPU verify                   │
└─────────────────────────────────────────────────────┘
```

### 4.2 流水线重叠：GPU 推理 + CPU 评估并行

```rust
/// 流水线执行器：GPU 生成 + CPU 评估重叠
struct PipelineExecutor {
    gpu: GpuEngine,
    cpu: CpuEngine,
    budget: TimeBudget,
}

impl PipelineExecutor {
    /// Phase 1a 流水线：GPU 回答 + CPU 微自评重叠
    async fn phase_1a(&self, query: &str) -> PhaseResult {
        // GPU: 生成直接回答
        let gpu_handle = self.gpu.chat_controlled(
            query, &DIRECT_ANSWER_CTL
        );

        // CPU: 同时准备微自评 prompt (prefill)
        let cpu_prefill = self.cpu.prefill(MICRO_CHECK_PROMPT);

        // 等待 GPU 完成
        let answer = gpu_handle.await?;
        cpu_prefill.await?;  // CPU prefill 应该早已完成

        // CPU: 微自评 (GPU 空闲，可以开始预热下一阶段)
        let micro_check = self.cpu.micro_evaluate(&answer, query).await?;

        // GPU: 立即开始预热 Phase 1b 的 KV Prefix (不等待微自评结果)
        let preheat_handle = self.gpu.prefill_prefix(SHARED_PREFIX);

        let d_task = self.dsr.update(micro_check.rating);

        // 如果需要 Phase 1b，KV Prefix 已经在预热了
        PhaseResult { answer, d_task, preheat: preheat_handle }
    }

    /// Phase 1b 流水线：方向并行 + Early Term
    async fn phase_1b_fast(&self, query: &str, n_dirs: usize) -> PhaseResult {
        let max_tokens = self.budget.max_tokens_for_direction(self.gpu.tps);

        // KV Prefix 已预热 → copy 到各 slot
        self.gpu.copy_kv_to_slots(n_dirs).await?;

        // 各方向并行生成
        let mut handles = FuturesUnordered::new();
        for (i, dir) in self.directions.iter().take(n_dirs).enumerate() {
            handles.push(self.gpu.generate_on_slot(i + 1, &dir.suffix, max_tokens));
        }

        // Early Termination: 第一个高置信结果就停
        let mut best_result = None;
        let mut best_conf = 0.0;
        while let Some(result) = handles.next().await {
            let r = result?;
            // CPU 微自评 (与 GPU 下一个方向并行)
            let check = self.cpu.micro_evaluate(&r, query).await?;

            if check.confidence > 0.85 {
                // 高置信 → 取消剩余方向
                handles.abort_all();
                best_result = Some(r);
                break;
            }

            if check.confidence > best_conf {
                best_conf = check.confidence;
                best_result = Some(r);
            }

            // 检查时间预算
            if self.budget.remaining() < Duration::from_millis(500) {
                handles.abort_all();
                break;
            }
        }

        PhaseResult { answer: best_result.unwrap(), d_task: self.dsr.d_task(), .. }
    }
}
```

---

## 五、缓存极限优化：50%+ 请求零推理

### 5.1 六层缓存级联（从快到慢）

| 层级 | 匹配方式 | 延迟 | FSRS 控制 | 命中率目标 |
|:----:|---------|:----:|-----------|:---------:|
| L0 | Hash 精确匹配 | <0.1ms | R_cache > 0.95 | 15% |
| L0.5 | 意图归一化匹配 | <2ms | R_cluster > 0.85 | 10% |
| L1 | 语义 cosine > 0.92 | <5ms | R_cache > 0.9 | 15% |
| L1.5 | 工具缓存 (hash) | <1ms | TTL 1h | 5% |
| L2 | 语义 + 场景标签 | <10ms | R_cache > 0.8 | 5% |
| L3a | 云端属性缓存 | <10ms | R > 0.85 | — |

**总命中率目标：50%+ 请求在缓存层零推理终止**

### 5.2 缓存写回策略：异步 + FSRS 优先级

```rust
impl CascadeCache {
    /// 异步写回：不阻塞响应
    async fn writeback_async(&self, query: &str, result: &str, d_task: f32) {
        let key = hash(query);
        let emb = self.embed.embed(query).await;

        // 1. L0 写入 (同步，<0.1ms)
        self.l0.insert(key, result.to_string());

        // 2. L0.5 意图归一化更新 (异步)
        let normalizer = self.normalizer.clone();
        tokio::spawn(async move {
            normalizer.update(&emb, result, d_task).await;
        });

        // 3. L1 写入 (异步)
        let l1 = self.l1.clone();
        tokio::spawn(async move {
            l1.insert(emb, result, d_task);
        });

        // 4. FSRS 更新 (异步)
        let fsrs = self.fsrs.clone();
        tokio::spawn(async move {
            fsrs.record_review(key, rating_from_d_task(d_task));
        });
    }
}
```

### 5.3 缓存主动刷新：FSRS 驱动

```rust
/// FSRS 缓存刷新策略
impl FsrsCacheManager {
    /// 后台定期扫描：哪些缓存即将过期？
    async fn refresh_soon_expiring(&self) {
        let now = now_timestamp();

        // 找出 R 值即将跌破阈值的缓存条目
        let expiring = self.cache_store.find_where(|entry| {
            let r = entry.fsrs_state.retrievability_at(now);
            r > 0.1 && r < 0.3  // 还没过期但快了
                && entry.access_count > 5  // 高频访问的才值得刷新
        });

        for entry in expiring {
            // 用 CPU 引擎轻量刷新（不占 GPU）
            tokio::spawn(async move {
                let fresh_result = cpu_engine.chat_controlled(
                    &entry.query, &REFRESH_CTL  // max 100 tokens
                ).await;

                if let Ok(refreshed) = fresh_result {
                    // 更新缓存内容，重置 FSRS 状态
                    entry.content = refreshed;
                    entry.fsrs_state.reset_stability();
                }
            });
        }
    }

    /// FSRS 冷热分离：热缓存常驻内存，冷缓存落盘
    async fn tiered_storage(&self) {
        let hot_entries = self.cache_store.find_where(|e| {
            e.fsrs_state.retrievability(now) > 0.7 && e.access_count > 10
        });
        // 热条目 → 内存 (DashMap)

        let warm_entries = self.cache_store.find_where(|e| {
            e.fsrs_state.retrievability(now) > 0.3
        });
        // 温条目 → SSD (mmap)

        let cold_entries = self.cache_store.find_where(|e| {
            e.fsrs_state.retrievability(now) <= 0.3
        });
        // 冷条目 → 压缩存储
    }
}
```

---

## 六、AutoThink 极速分类：零推理判定

### 6.1 规则引擎（替代 LLM 分类，延迟 -90%）

```rust
/// AutoThink 规则引擎：零推理难度分类
struct AutoThink {
    /// 关键词 → 场景类型映射
    keyword_map: HashMap<String, ScenarioType>,
    /// 正则模式 → 难度预估
    difficulty_patterns: Vec<(Regex, f32)>,
}

impl AutoThink {
    /// 规则分类：<1ms，零推理
    fn classify_rule(&self, query: &str) -> (ScenarioType, f32) {
        // 1. 关键词匹配
        let scenario = self.keyword_match(query)
            .unwrap_or(ScenarioType::GeneralQA);

        // 2. 难度启发式
        let difficulty = self.estimate_difficulty_heuristic(query);

        (scenario, difficulty)
    }

    fn estimate_difficulty_heuristic(&self, query: &str) -> f32 {
        let mut d = 5.0;  // 基准

        // 长度启发式：越长越难
        d += (query.len() as f32 / 100.0).min(2.0);

        // 否定词启发式：包含"不要"/"避免" → 更难
        if query.contains("不要") || query.contains("避免") || query.contains("except") {
            d += 1.0;
        }

        // 多部分启发式：包含"；"/"并且"/"同时" → 更难
        let multi_part_indicators = ["；", "并且", "同时", "以及", "additionally", "also"];
        let part_count = multi_part_indicators.iter()
            .filter(|p| query.contains(*p))
            .count();
        d += part_count as f32 * 0.5;

        // 代码启发式：包含代码特征 → 中等偏难
        if query.contains("```") || query.contains("fn ") || query.contains("def ") {
            d += 0.5;
        }

        // 数学启发式：包含数学符号 → 更难
        if query.contains("∫") || query.contains("∑") || query.contains("证明") {
            d += 2.0;
        }

        // 简单问题启发式：短+疑问词 → 简单
        let simple_indicators = ["是什么", "什么是", "what is", "定义", "define"];
        if query.len() < 30 && simple_indicators.iter().any(|s| query.contains(s)) {
            d -= 2.0;
        }

        d.clamp(1.0, 10.0)
    }
}
```

### 6.2 低置信回退：规则不确定时才用 LLM

```rust
impl AutoThink {
    fn classify(&self, query: &str, cpu: &CpuEngine) -> (ScenarioType, f32, f32) {
        let (scenario, difficulty) = self.classify_rule(query);

        // 规则置信度：关键词是否精确匹配
        let rule_confidence = if self.keyword_match(query).is_some() {
            0.9  // 精确匹配 → 高置信
        } else {
            0.5  // 模糊推断 → 低置信
        };

        // 低置信 → CPU 引擎辅助分类 (异步，不阻塞主路径)
        if rule_confidence < 0.7 {
            // 不等待，先用规则结果继续
            // CPU 分类结果用于更新规则引擎（离线学习）
            tokio::spawn(async move {
                let llm_result = cpu.classify(query).await;
                self.update_keyword_map(query, llm_result.scenario);
            });
        }

        (scenario, difficulty, rule_confidence)
    }
}
```

---

## 七、搜索引擎极速集成

### 7.1 Tier 分级 + 预取

```
Tier-1: 快速摘要 (并行 3 源, <300ms)
  → 每源返回 1-2 句摘要, 总计 <200 tokens
  → FAST 模式使用
  → 与 Phase 1a 并行预取

Tier-2: 深度全文 (按需, <2s)
  → 仅 --deep 模式
  → 或 Phase 1b 后 D_task 仍 > 6.0
  → 需要特殊参数开启
```

### 7.2 搜索结果注入：证据而非参考

```rust
/// 搜索结果极速注入
impl SearchIntegrator {
    /// FAST 模式：搜索结果作为 prompt 前缀注入
    fn inject_fast(&self, prompt: &str, search_ctx: &SearchContext) -> String {
        if search_ctx.results.is_empty() {
            return prompt.to_string();
        }
        // 极简注入：3 行事实
        let facts: Vec<&str> = search_ctx.results.iter()
            .take(3)
            .map(|r| r.summary.as_str())
            .collect();
        format!("已知事实:\n{}\n\n{}", facts.join("\n"), prompt)
    }

    /// DEEP 模式：搜索结果作为独立方向
    fn inject_deep(&self, directions: &mut Vec<Direction>, search_ctx: &SearchContext) {
        for result in &search_ctx.results {
            directions.push(Direction {
                name: format!("search_{}", result.source),
                prompt_template: format!("基于以下信息分析:\n{}\n\n{{query}}", result.content),
                temperature: 0.3,  // 低温度，忠实于搜索结果
                max_tokens: 200,
            });
        }
    }
}
```

---

## 八、后处理极速优化

### 8.1 流式输出：首字节 <100ms

```rust
/// SSE 流式输出：Phase-aware
impl StreamOutput {
    async fn stream_response(&self, phases: PhaseStream) {
        let mut stream = self.sse_stream();

        // Phase 1a 完成即开始输出（不等后续 Phase）
        if let Some(phase_1a) = phases.next().await {
            stream.send(Event::json(&StreamChunk {
                phase: "1a",
                content: phase_1a.answer,
                confidence: phase_1a.confidence,
                is_partial: true,  // 可能还会更新
            })).await;
        }

        // 后续 Phase 的改进以"补充"形式追加
        if let Some(phase_1b) = phases.next().await {
            stream.send(Event::json(&StreamChunk {
                phase: "1b",
                content: phase_1b.improvement,
                confidence: phase_1b.confidence,
                is_partial: true,
            })).await;
        }

        // 最终确认
        stream.send(Event::json(&StreamChunk {
            phase: "final",
            content: "",
            confidence: final_confidence,
            is_partial: false,
        })).await;
    }
}
```

### 8.2 格式化 + 缓存写回并行

```rust
/// 后处理流水线：格式化、缓存写回、FSRS 更新全部并行
async fn post_process(query: &str, result: &str, d_task: f32, cache: &CascadeCache) -> String {
    // 1. 格式化 (同步，<1ms)
    let formatted = format_output(result);

    // 2. 缓存写回 + FSRS 更新 (异步，不阻塞)
    let cache_handle = tokio::spawn(async move {
        cache.writeback_async(query, &formatted, d_task).await;
    });

    // 3. 难度 KNN 更新 (异步)
    let knn_handle = tokio::spawn(async move {
        oracle.difficulty_knn.insert(query_emb, d_task);
    });

    // 不等待异步任务，直接返回格式化结果
    formatted
}
```

---

## 九、FAST vs DEEP 完整对比

| 维度 | FAST (默认) | DEEP (--deep) |
|------|:-----------:|:-------------:|
| 硬时限 | 3s | 30s |
| 缓存阈值 | cos>0.92, R>0.9 | cos>0.85, R>0.7 |
| Phase 1a | ✅ max 200t | ✅ max 300t |
| Phase 1b | 2方向, max 150t/dir | 4方向, max 300t/dir |
| Phase 1c | ❌ 跳过 | ✅ 分支对战+交叉讨论 |
| Phase 2 | 快速 guide <500t | 完整教练 + 双模型审核 |
| Phase 3 | ❌ 跳过 | ✅ FSRS 收敛+提示词演化 |
| Phase 4 | ❌ 跳过 | ✅ 云端深度求解 |
| Phase 5 | 简单合成 <200t | 完整合成 + SelfCheck |
| 微自评 | ✅ (15t) | ✅ (15t) |
| Early Term | conf>0.85 | conf>0.9 |
| KV Prefix | ✅ (2 slot) | ✅ (4 slot) |
| 搜索 | Tier-1 预取 | Tier-1 + Tier-2 |
| 投机解码 | ❌ | ✅ (CPU draft + GPU verify) |
| 缓存写回 | L0+L1 异步 | L0+L1+L2 异步 |
| FSRS 更新 | 仅 R_cache | R_cache + R_prompt + S⁺/S⁻ |
| 意图归一化 | ✅ | ✅ |
| 预热 | 方向+搜索 | 方向+搜索+KV Prefix |
| 输出 | 流式 (首字节<100ms) | 流式 (首字节<100ms) |
| 质量标注 | 🟢/🟠 | 🟢/🟠/🔴 |

---

## 十、FSRS 参数极速调优

### 10.1 缓存 FSRS 参数

```rust
/// 缓存条目的 FSRS 状态
struct CacheFsrsState {
    difficulty: f32,    // D: 1..10, 该查询的固有难度
    stability: f32,     // S: 缓存答案的"记忆稳定性"
    // R = 0.9^(elapsed / S)
    // R > 0.9 → 缓存新鲜
    // R < 0.3 → 缓存可能过期
    last_review: u64,   // 上次验证时间
    review_count: u32,  // 验证次数
}

impl CacheFsrsState {
    /// 从微自评 rating 更新
    fn update(&mut self, rating: u8) {
        // FSRS SM-2 简化版
        match rating {
            4 => { // 解决 - 缓存非常可靠
                self.stability *= 2.5;
                self.difficulty = (self.difficulty - 0.5).max(1.0);
            }
            3 => { // 有帮助 - 缓存比较可靠
                self.stability *= 1.5;
            }
            2 => { // 无帮助 - 缓存可能过期
                self.stability *= 0.7;
                self.difficulty = (self.difficulty + 0.5).min(10.0);
            }
            1 => { // 倒退 - 缓存肯定过期
                self.stability *= 0.3;
                self.difficulty = (self.difficulty + 1.0).min(10.0);
            }
            _ => {}
        }
        self.stability = self.stability.clamp(0.1, 365.0);  // 0.1天到1年
        self.last_review = now_timestamp();
        self.review_count += 1;
    }
}
```

### 10.2 FSRS 自适应过期阈值

```rust
/// FSRS 自适应过期：不同场景不同阈值
struct AdaptiveExpiry {
    // 场景 → 过期阈值
    // 事实性场景 (代码/数学) → 阈值低 (0.05)，缓存长期有效
    // 时效性场景 (新闻/行情) → 阈值高 (0.5)，缓存快速过期
    scenario_thresholds: HashMap<ScenarioType, f32>,
}

impl AdaptiveExpiry {
    fn threshold(&self, scenario: &ScenarioType) -> f32 {
        self.scenario_thresholds.get(scenario).copied().unwrap_or(0.15)
    }

    /// 根据缓存命中/过期统计自动调整阈值
    fn auto_tune(&mut self, scenario: &ScenarioType, hit_rate: f32, stale_rate: f32) {
        let current = self.threshold(scenario);

        // 命中率低 + 过期率高 → 阈值太低 → 提高
        if hit_rate < 0.3 && stale_rate > 0.2 {
            self.scenario_thresholds.insert(
                scenario.clone(),
                (current * 1.2).min(0.8)
            );
        }

        // 过期率低 → 阈值可以降低 → 更多缓存命中
        if stale_rate < 0.05 {
            self.scenario_thresholds.insert(
                scenario.clone(),
                (current * 0.9).max(0.02)
            );
        }
    }
}
```

---

## 十一、速度优化效果预估

### 11.1 各路径耗时分析

```
路径 1: L0/L0.5 缓存命中
  Hash 查找 + FSRS R 判定 = 0.1ms
  ────────────────────────
  总计: <1ms ✅

路径 2: L1 语义缓存命中
  Embedding 计算 (BERT CPU) = 5ms
  Cosine 搜索 = 2ms
  FSRS R 判定 = 0.1ms
  ────────────────────────
  总计: <10ms ✅

路径 3: Phase 1a 直接回答 (简单问题)
  判定层 = 5ms
  GPU prefill (200t prompt) = 8ms
  GPU generate (200t output) = 8s / 25tps = ~80ms (云端更快)
  CPU 微自评 (15t) = 15ms
  后处理 = 1ms
  ────────────────────────
  总计: ~110ms ✅

路径 4: Phase 1a + 1b-FAST (中等问题)
  判定层 = 5ms
  Phase 1a = 100ms
  KV Prefix copy = 5ms
  2方向并行 generate (150t each) = 150t/25tps = 6s (本地) / 1s (云端)
  CPU 微自评 = 15ms
  后处理 = 5ms
  ────────────────────────
  总计: 本地 ~8s / 云端 ~1.5s ✅

路径 5: Phase 1a + 1b + 2-FAST (较难问题)
  判定层 = 5ms
  Phase 1a + 1b = 1.5s (云端)
  云端 guide (500t) = 500ms
  本地合成 (200t) = 200ms
  后处理 = 10ms
  ────────────────────────
  总计: ~2.5s ✅

路径 6: DEEP 全流程 (--deep)
  判定层 = 5ms
  Phase 1a = 100ms
  Phase 1b (4方向) = 2s
  Phase 1c (对战+交叉) = 4s
  Phase 2 (云端教练) = 2s
  Phase 3 (FSRS 收敛) = 1ms
  Phase 4 (云端求解) = 3s
  Phase 5 (合成) = 1s
  后处理 = 50ms
  ────────────────────────
  总计: ~12s ✅ (远低于 30s 预算)
```

### 11.2 请求分布预估

```
┌─────────────────────────────────────────────┐
│  L0/L0.5 缓存命中:  25%  │  <1ms           │
│  L1 语义缓存命中:    15%  │  <10ms          │
│  Phase 1a 终止:      35%  │  <200ms         │
│  Phase 1b-FAST 终止: 15%  │  <3s            │
│  Phase 2-FAST 终止:   7%  │  <5s            │
│  DEEP 全流程:         3%  │  <15s           │
└─────────────────────────────────────────────┘

加权平均延迟: 25%×1ms + 15%×10ms + 35%×200ms + 15%×3s + 7%×5s + 3%×15s
            = 0.25ms + 1.5ms + 70ms + 450ms + 350ms + 450ms
            ≈ 1.3s

P95 延迟: <5s
P99 延迟: <15s
```

---

## 十二、实现路线图（速度优先排序）

### Phase S0: 零推理判定层 (1 周)

```
1. L0 Hash 缓存 (DashMap)
2. AutoThink 规则引擎
3. FSRS Oracle 预判逻辑
4. TimeBudget 控制器
5. 意图归一化缓存 (L0.5)

验证: 50% 请求在 <10ms 内返回
```

### Phase S1: 快速生成层 (2 周)

```
1. Phase 1a + 微自评 (GPU+CPU 流水线)
2. Phase 1b-FAST (2方向 + Early Term)
3. KV Prefix 预热 (2 slot)
4. 搜索 Tier-1 预取
5. SSE 流式输出

验证: 80% 请求在 <500ms 内返回
```

### Phase S2: 缓存极限 (1 周)

```
1. L1 语义缓存 + FSRS R 判定
2. 缓存主动刷新 (FSRS 驱动)
3. 冷热分层存储
4. FSRS 自适应过期阈值
5. 难度 KNN 预估

验证: 缓存命中率 >50%
```

### Phase S3: DEEP 路径 (2 周)

```
1. Phase 1b-DEEP (4方向 + KV Prefix 4 slot)
2. Phase 1c (分支对战 + 交叉讨论)
3. Phase 2-DEEP (云端教练 + 双模型审核)
4. Phase 3-5 (FSRS 收敛 + 云端求解 + 合成)
5. 投机解码 (CPU draft + GPU verify)

验证: DEEP 全流程 <30s
```

### Phase S4: 预热 + 自演化 (1 周)

```
1. FSRS 预热器 (转移概率 + 缓存刷新)
2. 方向权重 EMA 先验
3. 提示词 P⁺/P⁰/P⁻ 移动
4. 三层记忆 (L1/L2/L3)
5. 离线蒸馏路由器

验证: 连续使用后平均延迟下降 30%+
```

---

## 十三、关键设计原则（速度优先版）

1. **缓存是第一加速器** — 50%+ 请求零推理终止
2. **FSRS 是预言机** — 在推理之前就预测答案是否可用
3. **规则 > 推理** — AutoThink 零推理分类替代 LLM classify
4. **Early Term 是默认** — 任何阶段高置信就停
5. **DEEP 需要显式开启** — `--deep` 参数才走完整路径
6. **时间预算是硬约束** — 超时截断，返回已有最佳
7. **GPU 不空转** — 空闲时预热 KV Prefix / 刷新缓存
8. **CPU 不等待** — 微自评与 GPU 推理流水线重叠
9. **异步是默认** — 缓存写回、FSRS 更新、搜索预取全部异步
10. **流式输出** — 首字节 <100ms，不等全部完成
11. **意图归一化** — 同一意图不同表述共享缓存
12. **预热是免费的** — 利用请求间隙预加载，零额外延迟

---

## 十四、与原架构的关键差异

| 维度 | 原架构 (质量优先) | 本架构 (速度优先) |
|------|:----------------:|:----------------:|
| 默认路径 | Phase 0→1a→1b→1c→2→3→5 | Phase 0→1a→(1b-FAST)→返回 |
| 最长路径 | 默认可达 | 需要 `--deep` |
| 缓存命中率 | ~30% | **>50%** (意图归一化+FSRS预判) |
| Phase 1c | 默认执行 | 仅 `--deep` |
| 分支对战 | 默认执行 | 仅 `--deep` |
| 云端教练 | D_task>5.0 | D_task>6.0 且 FAST 模式仅 guide |
| SelfCheck | Phase 5 标注 | 仅 `--deep` |
| 方向数 | 固定 4 | 动态 1-4 (时间预算决定) |
| max_tokens | 固定 | 动态 (时间预算决定) |
| 搜索 | 默认 Tier-1+2 | FAST 仅 Tier-1, DEEP 才 Tier-2 |
| 投机解码 | P3 可选 | 仅 `--deep` |
| 硬时限 | 无 | FAST 3s / DEEP 30s |
| FSRS 角色 | 缓存淘汰 | **预言机 + 预热器 + 淘汰器** |
| 意图归一化 | 无 | **L0.5 新增** |
| 难度预判 | 推理后 D_task | **KNN 预判 + 规则启发式** |
| 缓存刷新 | 被动过期 | **FSRS 主动刷新** |
| 预热 | 无 | **转移概率 + KV Prefix 预热** |
| 流式输出 | P3 规划 | **S1 实现** |
| 平均延迟 | ~2-3s | **~1.3s** |
| P95 延迟 | ~5s | **<3s** |
