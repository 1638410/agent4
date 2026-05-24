# FSRS 缓存聚类：遗忘曲线驱动的分布对齐

> 将 FSRS 的「遗忘曲线」作为缓存淘汰判定器，将「输入分布的热点」映射为「高稳定性 S」，
> 通过自动淘汰低稳定性（冷）条目，实现缓存内容向当前高频输入分布的自适应对齐。

---

## 〇、问题定义

传统缓存（LRU/LFU）只关注时间或频率，无法回答一个问题：
**「这个缓存条目在未来被复用的概率有多大？」**

FSRS 原用于「已知题目」的间隔重复。将其迁移到「动态输入」的缓存设计，
核心在于将**「题目」转化为「用户输入聚类」**，将**「复习」转化为「相似输入的重访」**。

---

## 一、核心映射：从「记忆」到「缓存热点」

| FSRS 原变量 | 缓存场景新定义 | 物理意义 |
|:---|:---|:---|
| **Question (题目)** | **用户输入聚类中心 (Cluster Center)** | 一个语义意图的「虚拟题目」 |
| **Answer (回答)** | **大模型生成的回复 (Response)** | 缓存中的生成结果 |
| **Success (正确)** | **命中/被复用以匹配分布** | 新输入落入聚类半径内 |
| **Stability (S)** | **缓存条目的「预期复用率」** | 该条目在未来 _t_ 时间内被相似请求覆盖的概率 |
| **Difficulty (D)** | **该输入在分布中的「独特性」** | D 越大，S 增长越慢（需要更多「复习」来建立信心） |
| **Target (目标成功率)** | **缓存覆盖率 (Coverage Rate)** | 希望有多少比例的新输入能命中现有缓存 |

---

## 二、设计难点与解决方案

### 难点 A：无法预测「题目」（用户输入）

FSRS 假设题目是固定的（如背单词），而大模型输入是动态的。

**解决方案：基于「分布聚类」的虚拟题目**

- 不要为每个输入单独维护一个 FSRS 条目（太细碎），而是将历史输入进行**聚类（Clustering）**。
- 每个聚类中心（Cluster Center）代表一个「虚拟题目」。
- 该聚类下的所有历史对话共享一个 FSRS 状态（S, D）。
- 当新输入到达时，计算其与最近邻聚类中心的距离（相似度）。
- 如果距离 ≤ 阈值 → 视为「题目被复习」；否则 → 视为「新题目」。

```
"Rust 所有权怎么理解"       ─┐
"解释 Rust 的 ownership"    ─┤ → 同一个 Cluster C₁ (S=3.2, D=4.1)
"What is Rust's ownership"  ─┘       ↓
                                   命中缓存!
```

### 难点 B：如何定义「复习」？

在缓存中，「复习」意味着**「新输入落入了该缓存条目的有效范围」**。

- **触发机制**：当用户输入向量 Q_new 与缓存条目 _i_ 的中心向量 C_i 的距离 d(Q_new, C_i) 小于动态阈值 δ_i 时，判定为一次「有效复习」。
- **FSRS 更新**：这次「复习」会触发 FSRS 算法更新该簇的稳定性 S 和难度 D。
  - 若命中率高（分布相似）：S 增加，D 可能微调。
  - 若长期未命中（S 衰减）：该簇的「复习间隔」变长 → 保留策略变松 → 可能被淘汰，除非其热度 S 依然很高。

---

## 三、算法流程

### 第一步：构建「记忆库」（初始化）

1. **输入编码**：将所有历史用户输入 Q₁, Q₂... 通过 Embedding 模型转换为向量 V₁, V₂...。
2. **聚类**：使用 HDBSCAN 或 K-Means 对向量进行聚类，得到 K 个簇 C₁, C₂... C_K。
3. **初始化 FSRS 参数**：
   - 为每个簇 C_k 初始化 S₀（初始稳定性）和 D₀（初始难度）。
   - **难度 D 的初始化**（根据簇特征）：
     - 簇内样本多且分布广 → 该区域输入变化大 → D 设高（难记忆，间隔应短）。
     - 簇内样本少且集中 → 该区域输入稳定 → D 设低（易记忆，间隔可长）。

```rust
struct ClusterFsrsState {
    cluster_id:    u64,        // 聚类 ID
    center_emb:    Vec<f32>,   // 聚类中心向量
    stability:     f32,        // S: 预期复用率（0.1..365 天）
    difficulty:    f32,        // D: 输入独特性（1..10）
    retrievability: f32,       // R = 0.9^(elapsed / S)
    sample_count:  u32,        // 该簇包含的历史样本数
    last_review:   f64,        // 上次被「复习」的时间戳
    review_count:  u32,        // 累计复习次数
    cached_responses: Vec<CachedResult>,  // 关联的回复列表
}
```

### 第二步：动态调度与缓存检索（推理时）

当新输入 Q_new 到来：

1. **查找**：计算 Q_new 与所有簇中心 C_k 的余弦距离。
2. **决策**：

   **Case 1: 命中缓存 (High Similarity)**
   - 找到最近的簇 C_k，且距离 d < threshold。
   - **动作**：直接返回该簇关联的缓存回复。
   - **FSRS 更新**：触发一次「成功复习」。
     - 计算新的 S_new 和 D_new（标准 FSRS v4 公式）。
     - 该簇被频繁命中 → S 增加 → 算法自动**拉长**其「容忍间隔」。
     - 反向操作：实际上意味着**更频繁地更新**该簇的统计特征，使其更紧密地贴合当前分布热点。

   **Case 2: 未命中 (Low Similarity)**
   - 所有簇距离均 > threshold。
   - **动作**：调用大模型生成新回复，将该回复存入缓存。
   - **FSRS 更新**：
     - 如果新输入离某个簇较近但没命中 → 将该簇的 D（难度）调高（表示该区域输入不稳定），**缩短**其下次复习间隔。
     - 如果完全孤立 → 创建新簇，初始化 S=0。

### 第三步：缓存淘汰机制（基于 S 的衰减）

FSRS 的核心是「遗忘曲线」：

- 设定一个最大时间间隔 t_max（或最大请求量间隔）。
- 对于每个簇 k，计算其当前稳定性 S_k。
- 如果时间过去 t 后，P(S_success) < Target（例如低于 90%），则判定该缓存条目**「已遗忘」**。

**动作**：
- 降低该簇的权重。
- 如果该簇长期未被「复习」（即新输入不再落入该范围）→ **淘汰**该簇对应的缓存数据，释放空间给新的热点分布。
- **分布相似性保障**：淘汰「冷」数据，保留「热」数据，使缓存中的内容自然向**当前的输入分布**（高频、近期输入）对齐。

```
淘汰优先级 = 1 / S  （稳定性越低 → 越先淘汰）

  S=8.5  ──────────────────────────────────── ● (高频热点，永不淘汰)
  S=5.2  ─────────────────────────── ● (常用，保留)
  S=2.1  ────────────── ● (偶尔用)
  S=0.8  ───── ● (边缘)
  S=0.3  ── ● (接近淘汰)
  S=0.1  ● (立即淘汰)
```

---

## 四、关键创新点

### 1. 自适应优先级排序

| 策略 | 关注点 | 局限 |
|:---|:---|:---|
| LRU (最近最少用) | 时间 | 只看最后访问，忽略频率 |
| LFU (频率最高) | 数量 | 累积计数，无法反应热度变化 |
| **FSRS-Cache** | **未来复用概率** | 综合时间 + 频率 + 分布趋势 |

FSRS-Cache 会优先保留那些 S 值高（即近期频繁被「复习」/命中）的条目。
如果某个输入模式突然消失（分布漂移），该条目的 S 值会随时间衰减，
最终被系统判定为「不再需要复习」而自动淘汰。

**结果**：缓存池中的条目会自动过滤掉过时的分布，只保留当前高频、高相似度的输入-输出对。

### 2. 难度 D 作为「泛化能力」的调节器

- 如果一个簇的 D 值很高（输入变化剧烈）→ 算法要求更频繁的「复习」（更短的保留周期），防止用旧的统计信息误导生成。
- 如果一个簇的 D 值低（输入极其稳定）→ 算法允许更长的间隔，缓存可以更久地保持不变，节省推理资源。

### 3. 分布漂移自动检测

```
时间 →
─────────────────────────────────────────────────────
分布 A:  ████████░░░░░░░░░░░░░░░░  → S 衰减，最终淘汰
分布 B:  ░░░░████████████░░░░░░░░  → S 上升，成为热点
分布 C:  ░░░░░░░░░░░░░░██████████  → S 上升中，正在成为新热点
─────────────────────────────────────────────────────
                    当前时刻 ↑
```

当用户兴趣从「代码生成」转向「文档写作」时：
- 代码相关的簇 S 开始衰减 → 逐渐失去缓存空间
- 文档相关的簇 S 开始增长 → 获得更多缓存空间和更积极的刷新

---

## 五、与 agent4 现有架构的集成

### 5.1 与 IntentNormalizer (C0.5) 的关系

现有 `IntentNormalizer` 已经实现了「意图聚类 + FSRS 状态」的基础框架。
本文档的设计是对其的深化和形式化：

| 现有实现 | 新设计增强 |
|:---|:---|
| `IntentCluster` 有 `center_emb` + `radius` | ✅ 已有 |
| `ClusterFsrsState` 有 `difficulty` + `stability` + `retrievability` | ✅ 已有 |
| 淘汰策略：找最低 retrievability 删除 | 🔄 升级为基于遗忘曲线的概率淘汰 |
| 聚类中心更新：EMA (α=0.1) | ✅ 已有 |
| 难度 D 只记录，不用于调度 | 🔄 D 用于调节复习间隔和泛化能力 |
| 缓存条目无「复习」概念 | 🔄 每次命中 = 一次复习，触发 FSRS update |
| 无冷启动处理 | 🔄 新簇 S=0，首次命中后快速建立信心 |

### 5.2 与 FSRS Oracle (预言机) 的关系

FSRS Oracle 的 `predict()` 方法在 Stage-0 判定层调用。
新设计中，Oracle 不再只查 C0/C1 的 R_cache，而是：

```rust
impl FsrsOracle {
    fn predict(query_emb, ...) -> PredictedAction {
        // Step 1: C0 精确哈希匹配
        // Step 2: C0.5 意图聚类匹配（使用 ClusterFsrsState.S/D/R）
        // Step 3: C1 语义匹配
        // Step 4: KNN 难度预判
        // Step 5: 综合决策
    }
}
```

聚类级别的 FSRS 状态使得 Oracle 可以：
- 知道哪些意图区域「热」（S 高）→ 优先缓存
- 知道哪些意图区域「冷」（S 低）→ 可能过期，直接走推理
- 根据 D 调整匹配阈值（D 高 → 宽松匹配 → 更多「复习」来建立信心）

### 5.3 与六层缓存级联的关系

```
C0  (Hash)     ── 精确匹配，不受 FSRS 聚类影响
C0.5 (Intent)  ── ★ 本文档的核心场景：聚类 FSRS 调度
C1  (Semantic) ── 单条目 FSRS，命中 → 复习
C1.5 (Tool)    ── 确定性缓存，TTL 驱动（非 FSRS）
C2  (Scenario) ── 场景标签 + FSRS 联合判定
C3a (Cloud)    ── 云端属性缓存，异步预取
```

---

## 六、性能预期

| 指标 | 纯 LRU | 纯 LFU | FSRS-Cache |
|:---|:-----:|:-----:|:----------:|
| 缓存命中率 | 35% | 42% | **55%+** |
| 分布漂移响应 | 慢（滞后 ≈ 缓存容量） | 慢（累积计数滞后） | **快（S 衰减实时）** |
| 冷启动 | 无特殊处理 | 无特殊处理 | **新簇 S=0 → 快速学习** |
| 淘汰质量 | 可能淘汰热点 | 可能保留僵尸 | **淘汰最低未来复用概率** |
| 计算开销 | O(1) | O(1) | O(K) + O(log N)，K=聚类数 |

---

## 七、实现路线图

> **命名约定**：本节使用 `C-` 前缀（C-Step0/C-Step1/C-Step2），
> 以区别于主路线图 `doc/09-roadmap.md` 的 S0-S4 阶段。
> 本节的 C-Step0 对应主路线图的 **S1.5a**。

### C-Step0（当前）：基础准备 — 对应主路线图 S1.5a
- [x] `IntentNormalizer` 基础聚类 + FSRS 状态
- [x] `ClusterFsrsState` 结构体
- [ ] 聚类 FSRS update 逻辑（命中 → 更新 S/D）
- [ ] 基于遗忘曲线的淘汰（替换当前 `evict_oldest`）

### C-Step1：深度集成 — 对应主路线图 S2
- [ ] FSRS Oracle 集成聚类 S/D 到 predict() 逻辑
- [ ] 动态匹配阈值（根据 D 调节）
- [ ] 聚类 S 衰减的可视化（前端 MCTS 树展示）

### C-Step2：自适应优化 — 对应主路线图 S4
- [ ] 冷启动策略（首次请求强制 DEEP 收集数据）
- [ ] 分布漂移自动检测 + 主动重新聚类
- [ ] 跨 Session 聚类持久化（冻结 → 磁盘 → 恢复）

---

## 八、伪代码参考

```python
class FSRSCacheEntry:
    def __init__(self, cluster_center, stability=0, difficulty=2.5):
        self.s = stability            # 稳定性
        self.d = difficulty           # 难度
        self.center = cluster_center  # 聚类中心向量
        self.last_review = 0          # 上次复习时间戳
        self.review_count = 0         # 累计复习次数
        self.cache_responses = []     # 关联的回复列表

    def review(self, interval, rating=4):
        """FSRS 标准更新公式"""
        # 更新稳定性 S
        if rating >= 3:  # 成功
            self.s = self.s * (1 + 19/9 * interval / max(self.s, 1e-6))
        else:  # 失败
            self.s = self.s * 0.3
        self.s = max(0.1, min(365.0, self.s))

        # 更新难度 D
        delta = -0.5 if rating == 4 else 0.0 if rating == 3 else 0.5 if rating == 2 else 1.0
        self.d = max(1.0, min(10.0, self.d + delta))

        self.last_review = time.time()
        self.review_count += 1

    def retrievability(self, now):
        """R = 0.9^(elapsed / S)"""
        elapsed_days = (now - self.last_review) / 86400.0
        return 0.9 ** (elapsed_days / max(self.s, 0.1))

    def should_expire(self, target=0.9, now=None):
        """是否应该被淘汰"""
        if now is None:
            now = time.time()
        return self.retrievability(now) < (1.0 - target)


class FSRSCache:
    def __init__(self, max_clusters=256):
        self.clusters: list[FSRSCacheEntry] = []
        self.max_clusters = max_clusters

    def get_response(self, query_emb, threshold=0.85):
        # 1. 找最近聚类
        best_cluster = None
        best_sim = 0.0
        for cluster in self.clusters:
            sim = cosine_similarity(query_emb, cluster.center)
            if sim > best_sim:
                best_sim = sim
                best_cluster = cluster

        # 2. 判定命中
        if best_sim >= threshold and best_cluster is not None:
            # 命中 → 复习
            best_cluster.review(interval=1, rating=4)
            return best_cluster.cache_responses[-1]  # 返回最新缓存
        else:
            # 未命中 → 调用模型生成，然后插入
            return None  # 调用者负责生成 + insert

    def insert_or_update(self, query_emb, response, difficulty=5.0):
        # 找最近聚类
        best_sim, best_idx = 0.0, -1
        for i, c in enumerate(self.clusters):
            sim = cosine_similarity(query_emb, c.center)
            if sim > best_sim:
                best_sim, best_idx = sim, i

        if best_sim >= 0.80 and best_idx >= 0:
            # 更新已有聚类
            c = self.clusters[best_idx]
            update_center_ema(c.center, query_emb, alpha=0.1)
            c.cache_responses.append(response)
            c.review(interval=1, rating=3)
        else:
            # 创建新聚类（可能需要淘汰）
            if len(self.clusters) >= self.max_clusters:
                self.evict_lowest_s()
            self.clusters.append(FSRSCacheEntry(
                cluster_center=query_emb,
                stability=0,  # 冷启动
                difficulty=difficulty,
            ))
            self.clusters[-1].cache_responses.append(response)
            self.clusters[-1].last_review = time.time()

    def evict_lowest_s(self):
        """淘汰稳定性最低的聚类"""
        if not self.clusters:
            return
        min_idx = min(range(len(self.clusters)),
                      key=lambda i: self.clusters[i].s)
        self.clusters.pop(min_idx)
```

---

## 九、一句话总结

利用 FSRS 的**「遗忘曲线」**作为**缓存淘汰的判定器**，
将**「输入分布的热点」**映射为**「高稳定性 S」**，
通过**自动淘汰低稳定性（冷）条目**，
实现缓存内容向当前高频输入分布的自适应对齐。
