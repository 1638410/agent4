# AutoThink 规则引擎：零推理场景分类

> 替代 LLM 分类，用关键词 + 启发式规则实现 <1ms 零推理的场景判定。
> 参考：optillm-rs AutoThink（5 因子复杂度分析）。

---

## 一、设计定位

在 Stage-0 判定层中，AutoThink 的职责是在 <1ms 内完成两项判定：

1. **场景标签** — 查询属于哪种场景（代码生成 / 数学推理 / 事实问答 / ...）
2. **难度预判** — 从启发式规则估算 `D_task` 初始值

全部零推理 token，不调用任何 LLM。仅当规则置信度不足时回退到 CPU LLM（异步，不阻塞主路径）。

---

## 二、场景标签（`Scenario` 枚举）

| 场景 | 说明 | 默认可缓存率 | 路由偏好 |
|------|------|:-----------:|---------|
| `CodeGen` | 代码生成/审查/调试 | 0.85 | FAST, 高缓存 |
| `MathDerivation` | 数学推导/证明 | 0.60 | DEEP 倾向 |
| `FactQA` | 事实问答 | 0.80 | FAST, 高缓存 |
| `CreativeWriting` | 创意写作/头脑风暴 | 0.15 | 低缓存, 需推理 |
| `NewsAnalysis` | 新闻/时事分析 | 0.30 | 需搜索 |
| `RealTimeData` | 实时数据/行情 | 0.05 | 强制穿透, 不缓存 |
| `Translation` | 语言翻译 | 0.70 | FAST |
| `Summarization` | 文本摘要 | 0.55 | FAST |
| `GeneralQA` | 通用问答（兜底） | 0.40 | 保守路径 |

完整场景列表及缓存率见 `src/models/auto_think.rs:33-54`。

---

## 三、关键词规则库

关键词匹配采用加权命中，权重反映场景确定性：

| 场景 | 关键词（中/英） | 权重 |
|------|------------|:---:|
| `CodeGen` | `fn`, `def`, `class`, `代码`, `写一个`, `修复`, `bug`, `编译`, `rust`, `python`, `cargo`, `npm` | 0.9 |
| `MathDerivation` | `证明`, `推导`, `积分`, `微分`, `矩阵`, `∑`, `∞`, `√`, `log`, `方程`, `prove`, `theorem` | 0.85 |
| `FactQA` | `是什么`, `为什么`, `什么时候`, `多少`, `定义`, `what is`, `define`, `who`, `when`, `where` | 0.8 |
| `CreativeWriting` | `写一个故事`, `诗`, `创意`, `想象`, `小说`, `文案`, `story`, `poem`, `creative` | 0.7 |
| `NewsAnalysis` | `新闻`, `最新`, `发生`, `事件`, `news`, `latest`, `recent` | 0.75 |
| `RealTimeData` | `股票`, `汇率`, `行情`, `现在`, `当前`, `股价`, `stock`, `price`, `实时` | 0.8 |
| `Translation` | `翻译`, `translate`, `用.*文`, `in english`, `en français` | 0.85 |
| `Summarization` | `总结`, `摘要`, `概括`, `summarize`, `tldr`, `要点` | 0.8 |

**匹配规则**：取加权命中总和最高的场景标签。无命中 → `GeneralQA`。

---

## 四、5 因子启发式难度预估

基于 optillm-rs AutoThink 的 5 因子模型适配：

| 因子 | 权重 | 检测逻辑 | 贡献 |
|------|:---:|---------|------|
| **长度** (Length) | 20% | `len(query)` / 200, clamp [0,2] | +0..2 |
| **词汇复杂度** (Vocab) | 25% | 平均词长 > 6 → +1; 领域术语密度 | +0..2 |
| **推理关键词** (Reasoning) | 25% | 加权检测：证明/推导=+1, 分析/优化=+0.8, 解释/比较=+0.6 | +0..2 |
| **领域指示** (Domain) | 15% | 含代码块标识 → +0.5; 数学符号 → +2; 逻辑联结词 → +1 | +0..2 |
| **结构复杂度** (Struct) | 15% | 多问题分隔 (；/并且/同时) → +0.5×count; 嵌套结构 → +1 | +0..1 |

```
D_task = 3.0 + Σ(factor_weight × factor_score)
```

- `D_task < 4.0` → 简单（Phase 1a 可能终止）
- `D_task 4.0-6.0` → 中等（Phase 1b 多方向）
- `D_task 6.0-8.0` → 较难（3 方向 + 搜索）
- `D_task > 8.0` → 需 DEEP 路径

**冷启动**：当 FSRS KNN 无历史数据时，AutoThink 的启发式 D_task 作为初始值。详见 `doc/01-fsrs-oracle.md` Step 4。

---

## 五、低置信度回退协议

规则引擎的置信度取决于关键词匹配的精确度：

| 规则置信度 | 含义 | 行为 |
|:---------:|------|------|
| ≥ 0.9 | 精确关键词命中 | 直接使用规则结果 |
| 0.7-0.9 | 关键词部分命中 | 使用规则结果，但标记 `low_confidence` |
| < 0.7 | 无精确命中 | 规则结果仍返回；同时触发 CPU LLM 异步分类（不阻塞主路径） |

**回退分类**由 CPU 引擎执行（1.5B-Q8，约 50 tok/s），结果用于：
- 修正当前请求的场景标签（影响后续 Phase 路径选择）
- 更新关键词库（离线学习）

---

## 六、离线学习机制

关键词库不是静态的。当 CPU LLM 的分类结果与规则引擎不一致时，更新权重：

```
规则判定: CodeGen (weight=0.9)
CPU LLM:  CodeGen (weight=0.85)  ← 一致 → 确认，权重+0.01
规则判定: GeneralQA (weight=0.3)
CPU LLM:  MathDerivation (weight=0.7) ← 不一致 → 对未覆盖的关键词追加到 MathDerivation 词库
```

- 更新频率：每 50 次低置信度分类 → 批量更新
- 新场景自动归类为 `GeneralQA`，积累 20 次同样分类后创建新标签

---

## 七、已知缺口

| 缺口 | 影响 | 缓解 |
|------|------|------|
| 新领域未覆盖 | ~10-15% 请求分类不准 | 自动降级到 `GeneralQA`（最保守路径） |
| 同义词/新问法 | 关键词未命中 | CPU LLM 回退 + 离线学习补充 |
| 混合意图（一题多场景） | 单一标签不充分 | 当前取最高得分标签（单一标签模式）；多标签扩展待 S4 |

详见 `doc/appendices/known-defects.md` §二。

---

## 八、代码位置

- **实现**: `src/models/auto_think.rs`（451 行）
- **调用方**: Stage-0 判定层 → `FsrsOracle::predict()` → `AutoThink::classify()`
- **接入状态**: ⚠️ 已实现但未接入执行管线（见 `doc/10-fsrs-integration-plan.md`）
- **参考实现**: `ai/agent/optillm-rs/docs/strategies/autothink.md`

---

## 九、与 FSRS Oracle 的协作

在 `FsrsOracle::predict()` 的 Step 4 中，AutoThink 的分类结果与 FSRS KNN 难度预估融合：

```rust
let (scenario, heuristic_d) = AutoThink::classify_rule(query);
let knn_d = estimate_difficulty_knn(query_emb);
let d_task = weighted_avg(heuristic_d, knn_d);  // KNN 权重随历史数据量增长
```

- 冷启动（KNN 无数据）：全部信任 AutoThink 启发式
- 预热后（KNN > 20 条）：KNN 权重逐渐上升至 0.7

详见 `doc/01-fsrs-oracle.md` §二 Step 4。
