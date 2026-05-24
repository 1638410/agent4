# FSRS 预言机：零推理预判引擎

> FSRS 在本架构中的角色从「调度器」升级为「预言机」——在推理开始前就预测答案是否可用。

---

## 一、FSRS 三重角色

```
角色 1: 预言机 (Oracle)   → 零推理预判：缓存命中？难度几何？方向数？
角色 2: 预热器 (Preheater) → 请求间隙预加载：KV Prefix + 方向 prompt
角色 3: 淘汰器 (Evictor)   → 传统职责：R < 阈值 → 移入深层存储
```

## 二、FSRS Oracle 决策流程

> **术语**：`R_cache` = 缓存可回忆性 (Cache Retrievability)，公式见 §三。
> 本文档中 `R` 均为 `R_cache` 的简写。

```rust
struct FsrsOracle {
    // 缓存可回忆性: R_cache = 0.9^(elapsed / stability_cache)
    cache_retrievability: HashMap<CacheKey, FsrsState>,
    // 场景可缓存率统计 (code_review 85%, creative_writing 15%)
    scenario_cacheability: HashMap<String, CacheStats>,
    // 方向先验: EMA 全局先验 → 预测哪个方向最可能成功
    direction_prior: EmaPriorTable,
    // 难度 KNN: 存储 (query_emb, final_D_task) 对
    difficulty_knn: VectorDB,
}

impl FsrsOracle {
    /// 核心方法：零推理预判，返回 (action, estimated_ms)
    /// 
    /// 注意：FSRS 建议的方向数可能被 TimeBudget 硬约束覆盖。
    /// 最终方向数 = min(FSRS.recommend(), TimeBudget.cap())
    /// 见 doc/05-time-budget.md §三。
    /// ⚠️ 代码对齐: 实际签名是 `predict(&self, query_emb, c0_hit, c1_hit, c1_near_miss, scenario, is_cold_start)` — 6参数同步方法。见 `src/fsrs/oracle.rs:310`。
    fn predict(query_emb, c0_hit, c1_hit, c1_near_miss, scenario, is_cold_start) -> PredictedAction {
        // Step 1: C0 精确匹配 (0.1ms)
        if hit C0 + R_cache > 0.95 { return ReturnCached }

        // Step 2: C0.5 意图归一化匹配 (2ms)
        // 查找最近意图聚类，语义等价查询共享缓存
        if c0.5_hit + R_cluster > 0.85 { return ReturnCached }

        // Step 3: C1 语义匹配 + FSRS 判定 (5ms)
        if cosine > 0.92 && R_cache > 0.9  { return ReturnCached }
        if cosine > 0.85 && R_cache > 0.7  { return FastGenerateWithHint }

        // Step 4: KNN 难度预判 (2ms)
        let d = estimate_difficulty_knn(query_emb);

        // Step 5: 场景可缓存率 + AutoThink 分类
        let cacheability = scenario_cacheability[scenario];
        let (scenario, d2) = AutoThink::classify_rule(query);
        let d = weighted_avg(d, d2);

        // Step 6: 综合决策 (FSRS 建议值；TimeBudget 为硬上限)
        match (d, cacheability) {
            d < 3.0           => FastGenerate(200t)
            d < 5.0 && c>0.6  => FastGenerateWithSearch(500t)
            d < 6.0            => MultiDirection(2)
            d < 8.0            => MultiDirection(3)
            _                  => DeepPath
        }
    }

    /// KNN 难度估计：找最相似的 5 个历史查询
    fn estimate_difficulty_knn(query_emb) -> f32 {
        let neighbors = self.difficulty_knn.search(query_emb, 5);
        // 冷启动：无邻居 → 保守估计，建议走 DeepPath 收集数据
        // 与 known-defects.md 缺陷八的缓解措施一致：首次请求强制走 DEEP
        if neighbors.is_empty() { return 8.0 /* → DeepPath */ }
        // 距离加权平均
        weighted_avg(neighbors)
    }
}
```

## 三、Cache FSRS 参数

```rust
struct CacheFsrsState {
    difficulty: f32,    // D: 1..10, 该查询的固有难度
    stability: f32,     // S: 缓存答案的"记忆稳定性", 0.1..365 天
    last_review: u64,   // 上次验证时间戳
    review_count: u32,  // 验证次数
}

impl CacheFsrsState {
    /// R_cache = 0.9^(elapsed / S)
    /// 注：本架构使用简化的指数衰减公式替代标准 FSRS 公式 R = (1 + t/(9×S))^(-1)。
    /// 在目标区间内差值 <5%，计算更简单。实现时可替换为原公式。
    fn retrievability(&self, now: u64) -> f32 {
        0.9_f32.powf((now - self.last_review) as f32 / self.stability)
    }

    // 从微自评 rating 更新
    fn update(&mut self, rating: u8) {
        match rating {
            4 => { self.stability *= 2.5; self.difficulty -= 0.5; }
            3 => { self.stability *= 1.5; }
            2 => { self.stability *= 0.7; self.difficulty += 0.5; }
            1 => { self.stability *= 0.3; self.difficulty += 1.0; }
        }
        self.stability = self.stability.clamp(0.1, 365.0);
    }
}
```

## 四、KNN 难度预判

```
                                 ^
                                 │ cosine
                                 │
     ┌───────────────────────────┼───────────────────┐
     │  ┌─────┐                  │                   │
     │  │历史 │ D=2.1            │   ┌─────┐         │
     │  │查询 │                  │   │ 新  │         │
     │  │     │  ┌─────┐        │   │查询 │ D=?     │
     │  │ D=3.5  │     │ D=4.2  │   │     │ K=5     │
     │  │     │  │ D=6.8         │   │     │         │
     │  └─────┘  └─────┘        │   └─────┘         │
     │           ┌─────┐        │                    │
     │           │D=7.1│        │                    │
     │           └─────┘        │                    │
     └───────────────────────────────────────────────┘

  找到 K=5 最近邻居 → D_task = 加权中位数
  未知查询 → 默认 5.0 (中等难度)
```

## 五、意图归一化缓存

```
同一意图不同表述 → 共享缓存:

  "Rust 所有权怎么理解"       ─┐
  "解释 Rust 的 ownership"    ─┤
  "Rust 的 owned/borrow"      ─┤ → 同一缓存键 → 一次推理
  "What is Rust's ownership"  ─┘
```

```rust
struct IntentNormalizer {
    clusters: Vec<IntentCluster>,   // 聚类中心
    cluster_cache: HashMap<ClusterId, CachedResult>,
}

struct IntentCluster {
    center_emb: Vec<f32>,          // 聚类中心 embedding
    radius: f32,                   // 聚类半径 (cosine distance)
    fsrs_state: FsrsState,         // 整个聚类的 FSRS 状态
    sample_count: u32,
}
```

## 六、FSRS 预热器

```rust
struct FsrsPreheater {
    // 用户会话模式：上一个问题 → 下一个问题的转移概率
    transition_matrix: HashMap<ScenarioType, Vec<(ScenarioType, f32)>>,
}

impl FsrsPreheater {
    /// 当前请求完成后，预测下一个可能的请求
    async fn on_request_complete(scenario, result) {
        // 1. 查转移概率
        if let Some(transitions) = self.transition_matrix.get(&scenario) {
            for (next_scenario, prob) in transitions {
                if *prob > 0.3 {  // 概率 > 30% → 值得预热
                    self.preheat(WarmCache(next_scenario));
                }
            }
        }
        // 2. FSRS R 值衰减检查：哪些缓存即将过期？
        //    主动刷新（后台轻量推理）
        // 3. 方向权重预热：预加载最可能的方向 prompt
    }
}
```

---

## 七、FSRS 缓存聚类（设计深化）

> 详细设计见 **`doc/12-fsrs-cache-clustering.md`**。

传统 FSRS 将「题目」视为固定实体（如背单词）。
在 agent4 的缓存场景中，我们将其升级为**「虚拟题目」——意图聚类（IntentCluster）**：

| 维度 | 传统 FSRS | agent4 FSRS 缓存聚类 |
|:---|:---|:---|
| 题目 | 已知单词 | 用户输入聚类中心 |
| 回答 | 记忆结果 | 大模型生成回复 |
| 复习 | 再次看到同一单词 | 新输入落入聚类半径内 |
| 稳定性 S | 记忆强度 | 该意图区域的预期复用率 |
| 难度 D | 单词固有难度 | 该输入分布的独特性/变化程度 |
| 遗忘 | 长期不复习 → 忘记 | 长期无命中 → 淘汰缓存 |

**核心机制**：FSRS 的遗忘曲线作为缓存淘汰判定器。
- S 高的聚类（热点）→ 保留并主动刷新
- S 衰减到低于阈值的聚类（冷数据）→ 自动淘汰
- 新的输入模式 → 创建新聚类（S=0），快速学习

**结果**：缓存池自动向当前高频输入分布对齐，无需手动调参。
