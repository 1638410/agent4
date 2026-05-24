# 文档勘误与修正指南

> 对 `agent4/doc/` 全部 Markdown 文档（主体 11 + 附录 2 + python/ 1 = 14 个）做交叉审阅，
> 逐条列出发现的一致性问题、逻辑缺陷、架构冲突、缺失内容，
> 并给出具体修正方案与优先级。

**审阅范围**：README.md + 00-14 号文档 + appendices/ + python/  
**审阅日期**：2026-05-14  
**最后更新**：2026-05-21（全部 19 项 E001-E019 已修复 + 新增 13/14 号文档 + 跨项目完整性补充）

---

## 一、缺失文件（阻断级）

### ❌ E001 — `06-auto-think.md` 缺失

| 字段 | 内容 |
|------|------|
| **严重度** | **阻断** |
| **影响范围** | README 文档地图、00/01/07/09、known-defects |
| **现象** | README 第 29 行列出 `├── 06-auto-think.md ← AutoThink 规则引擎`，但文件不存在 |
| **引用数量** | 5 个文档共 7 处引用 `AutoThink`，均指向该文档或期望有独立说明 |

**涉及引用**：
- `00-core-architecture.md` L82：`结合 AutoThink 规则分类`
- `01-fsrs-oracle.md` L42-44：`AutoThink::classify_rule(query)` 伪代码
- `07-gpu-cpu-pipeline.md` L24：`AutoThink 回退分类 (低置信时)`
- `09-roadmap.md` L12：`AutoThink 规则引擎 | models/auto_think.rs | 分类准确率 > 80%`
- `appendices/known-defects.md` L22-29：`AutoThink 规则覆盖不全 [严重: 中]`

**修正方案**：
1. 新建 `06-auto-think.md`，至少包含：
   - 规则引擎的触发条件（何时退化为规则分类）
   - 关键词库覆盖的场景标签列表（与 FSRS scenario 标签一致）
   - 低置信度回退到 CPU LLM 分类的阈值与协议
   - 规则从 LLM 分类结果中离线学习的机制
   - 当前已知覆盖不全的场景清单（从 known-defects 迁移）
2. 若短期内不打算写，则从 README 文档地图中删除该行，并在 01-fsrs-oracle.md 的 Step 4 处补充内联说明。

---

## 二、命名冲突（高危 — 直接导致实现错误）

### ❌ E002 — L1/L2/L3 三重命名冲突

| 字段 | 内容 |
|------|------|
| **严重度** | **高危** |
| **影响范围** | 00、04、08 三份核心文档 |

三套独立的命名体系共用 `L0/L1/L2/L3` 标识符：

| 体系 | 来源 | L0 | L1 | L2 | L3 |
|------|------|----|----|----|----|
| **漏斗层** | `00-core-architecture.md` | 零推理判定层 | 预热层 | 生成层 | 后处理层 |
| **缓存级联** | `04-cache-optimization.md` | Hash 精确匹配 | 语义 cosine | 语义+场景标签 | 云端属性缓存 |
| **记忆体系** | `08-three-layer-memory.md` | — | 工作记忆（Active） | 缓存记忆（Cache+RAG） | 归档（Archive） |

**危害**：
- `08-three-layer-memory.md` §四 原文：「FAST 路径: 不走 L1，仅查 L0/L0.5/L1」——此句中第一个 L1 指记忆-L1（工作记忆），第二个 L1 指缓存-L1（语义 cosine），读者不可能分辨。
- 实现者若按字面理解「L1 语义缓存命中 → 不经过 L1」会写出逻辑错误的分支。

**修正方案**：
- **漏斗层** 保留「Layer 0/1/2/3」中文全称「判定层/预热层/生成层/后处理层」，或改用 `Stage-0/1/2/3`。
- **缓存级联** 统一改前缀为 `C-`（Cache），如 `C0 Hash` / `C0.5 Intent` / `C1 Semantic` / `C1.5 Tool` / `C2 Scenario` / `C3a Cloud`。在 `04-cache-optimization.md` 开头增加术语对照表。
- **记忆体系** 统一改前缀为 `M-`（Memory），如 `M1 Active` / `M2 CacheRAG` / `M3 Archive`。在 `08-three-layer-memory.md` 开头增加术语对照表。
- 全局约定：任何文档使用 `L0/L1/L2/L3` 不带前缀时，必须在该文档第一节声明所属体系。

---

### ❌ E003 — "Phase 5" 编号跳跃

| 字段 | 内容 |
|------|------|
| **严重度** | **中危** |
| **影响范围** | 00、02、03 |

FAST 路径实际只有 3 个生成阶段（1a → 1b → 2），但合成步骤却命名为 Phase 5，造成编号断裂。DEEP 路径的 Phase 5 是「完整合成+SelfCheck」，FAST 的 Phase 5-FAST 是「简单合成 200t」，二者同名但语义不同。

**修正方案**：
- FAST 路径中的合成步骤改称 `Phase-Synth-FAST` 或直接用中文「合成阶段 (FAST)」。
- 或在 00 中增加行：「注意：Phase 编号按 DEEP 全流程命名，FAST 路径跳过的 Phase（3、4）在 FAST 语境下不存在，仅保留 Phase 5 的编号以便对照」。

---

## 三、数值/时间线不一致（高危 — 工程上不可实现）

### ❌ E004 — Phase 1a 延迟数字自相矛盾

| 字段 | 内容 |
|------|------|
| **严重度** | **高危** |
| **涉及文档** | 00、02、05、07、09 |

**矛盾链**：
1. `07-gpu-cpu-pipeline.md` 声明 GPU 引擎规格：`7B-Q4, ~25 tok/s`
2. `02-fast-path.md` 声明 Phase 1a 生成：`max 200 tokens`
3. 200 tokens ÷ 25 tok/s = **8 秒**
4. 但 `00-core-architecture.md` L123 称 Phase 1a `<200ms`
5. `05-time-budget.md` L58 分配 Phase 1a 预算为 `200ms`
6. `09-roadmap.md` 验证指标为 `单次回答 < 200ms`

**结论**：200ms 内不可能以 25 tok/s 生成 200 tokens。要么 tok/s 远高于 25（需标注硬件假设），要么 token 上限远低于 200，要么延迟预期需修正。

**同样问题出现在**：
- `07-gpu-cpu-pipeline.md` L23：`微自评 (15 tokens, <20ms)` —— 15 tokens ÷ 15 tok/s (CPU) = 1 秒，不是 20ms。
- `07-gpu-cpu-pipeline.md` L115-116：`CPU draft 200 tokens (13ms)` + `GPU verify 200 tokens (8ms)` —— 按 15 tok/s 和 25 tok/s，实际应为 ~13s 和 ~8s。

**修正方案**：
1. 在 `07-gpu-cpu-pipeline.md` 开篇增加「硬件假设」小节，说明 GPU（如 RTX 4090）上 7B-Q4 实际吞吐量（batch=1 时约 80-120 tok/s，batch=4 时更高）。
2. 重新核算所有时间线：
   - Phase 1a 若 200 tokens @ 100 tok/s → **~2s**（非 200ms），需更新 00/02/05/09。
   - CPU 微自评 15 tokens @ 50 tok/s (1.5B-Q8 on modern CPU) → **~300ms**（非 15ms）。
   - 投机解码 draft/verify 时间同理。
3. 或者：将 Phase 1a 的 token 上限从 200 降到 ~50，使 50/100 = 500ms 进入可信区间。

---

### ❌ E005 — Phase 3 时间预算 1ms vs 2s

| 字段 | 内容 |
|------|------|
| **严重度** | **高危** |
| **涉及文档** | 05、03 |

| 文档 | Phase 3 时长 |
|------|:-----------:|
| `05-time-budget.md` (DEEP 预算表) | **1ms**（累积 18.506s） |
| `03-deep-path.md` (时间线) | **2s**（T=18s → 20s） |

Phase 3 的内容是「FSRS 收敛 + 提示词演化」，其中：
- 权重计算（EMA α 混合）确实 ~1ms 可完成
- 但提示词 P⁺/P⁰/P⁻ 移动规则涉及多分支胜负统计和排序，尤其在 4 方向场景下，可能需数十 ms
- 更重要的是，它位于云端教练（Phase 2）之后、云端深度求解（Phase 4）之前，2s 的预算更合理，因为 Phase 3 的提示词演化结果需要被 Phase 4 使用

**修正方案**：
- 统一为 **2s**：将 `05-time-budget.md` DEEP 表格中 Phase 3 预算从 1ms 改为 2s，调整累积时间（Phase 4 起依次推后 2s）。
- 或拆分为 Phase 3a（权重收敛，<1ms）+ Phase 3b（提示词演化，<2s），细化到两个子步骤。

---

### ❌ E006 — 请求分布百分比跨文档不一致

| 字段 | 内容 |
|------|------|
| **严重度** | **中危** |
| **涉及文档** | 00、02、04 |

**00 的分布**（占全部请求）：
- L0/L0.5 缓存命中: 25%
- L1 语义缓存命中: 15%
- Phase 1a 终止: 35%
- Phase 1b-FAST 终止: 15%
- Phase 2-FAST 终止: 7%
- DEEP 全流程: 3%
- **总和: 100% ✓**
- 缓存总命中: 25%+15% = **40%**

**04 的缓存命中率目标**：
- L0: 15% + L0.5: 10% + L1: 15% + L1.5: 5% + L2: 5% = **50%**
- 这 50% 大致对应 00 中的 40%（L0+L0.5+L1）+ 额外的 10%（L1.5+L2）

**02 的 FAST 路径内部分布**：
- Phase 1a 终止: **80%**（of FAST）
- Phase 1b-FAST 终止: **15%**（of FAST）
- Phase 2-FAST 终止: **4%**（of FAST）
- FAST 占全部 85%，则换算为全部：
  - Phase 1a: 80%×85% = 68%
  - Phase 1b: 15%×85% = 12.75%
  - Phase 2: 4%×85% = 3.4%
- 但 00 说 Phase 1a=35%, Phase 1b=15%, Phase 2=7% —— **完全不一致**。

**根源**：00 和 02 用了不同基数的百分比，且未标注基数。00 的 35% 可能指「cache 未命中且进入生成层的请求中 35%」，而 02 的 80% 可能指「FAST 模式下进入 Phase 1a 的请求中 80%」。

**修正方案**：
- 所有百分比必须显式标注基数（分母），如「占全部请求」「占 FAST 路径请求」「占进入生成层的请求」。
- 推荐以 README 的单一真值表为准，各文档引用时注明「见 README 核心指标」。
- 在 README 中补入完整的请求分布真值表（包含基数标注）。

---

## 四、术语/语义不一致（中危 — 阻碍理解）

### ⚠️ E007 — "宽松" vs "严格" 用词错误

| 字段 | 内容 |
|------|------|
| **严重度** | **低危** |
| **涉及文档** | 03 |

`03-deep-path.md` §三 L38：  
> 「Early Term 宽松: conf > 0.9 才停 (FAST 是 0.85)」

- conf > 0.9 比 conf > 0.85 **更难满足** → 应描述为「更严格」而非「更宽松」。
- DEEP 路径之所以设更高阈值，是因为它后续还有 Phase 1c/2/3/4 可以继续优化，没必要过早截断。

**修正**：将「宽松」改为「严格」，或改为「DEEP Early Term 阈值更高 (0.9 > 0.85)，避免过早截断」。

---

### ⚠️ E008 — R_cache / R / retrievability 混用

| 字段 | 内容 |
|------|------|
| **严重度** | **低危** |
| **涉及文档** | 00、01、04、old-arch-reference |

| 文档 | 使用的术语 |
|------|-----------|
| 00 | `R_cache` |
| 01 | `R_cache` (结构体字段), `R` (伪代码) |
| 04 | `R_cache`, `R` |
| old-arch | `R_cache` |

建议统一为 `R_cache`（缓存可回忆性），在 01 首次出现时给出完整定义：  
`R_cache = 0.9^(elapsed / stability)`，并在术语表中记录。

---

### ⚠️ E009 — FSRS 公式简化未注明

| 字段 | 内容 |
|------|------|
| **严重度** | **低危** |

`01-fsrs-oracle.md` 使用 `R = 0.9^(elapsed / S)` 作为 retrievability 公式。标准 FSRS 的 retrievability 公式为：

```
R(t, S) = (1 + (t / (9 × S)))^(-1)
```

使用 `0.9^(t/S)` 是指数衰减近似，在 t ≪ S 时数值接近，但 S 较大时偏差显著。

**修正**：在 01 中注明「本架构使用简化的指数衰减公式 0.9^(elapsed/S) 替代标准 FSRS 公式，理由：计算更简单、差值在目标区间内 <5%。若需严格一致，可在实现时替换为原公式。」

---

## 五、架构/逻辑缺陷（中危 — 导致运行时问题）

### ⚠️ E010 — 方向数决策的双重控制无优先级

| 字段 | 内容 |
|------|------|
| **严重度** | **中危** |
| **涉及文档** | 01、05 |

两个独立机制都会决定方向数：

1. **FSRS Oracle**（`01-fsrs-oracle.md` Step 5）：按难度分类：
   - D<3 → 1 方向
   - D 3-5 → 1-2 方向
   - D 5-6 → 2 方向
   - D 6-8 → 3 方向
   - D>8 → 4 方向

2. **TimeBudget**（`05-time-budget.md` §三）：按剩余时间：
   - 剩余 <0.5s → 1 方向
   - 剩余 0.5-1s → 2 方向
   - 剩余 1-2s → 3 方向
   - 剩余 >2s → 4 方向

**冲突场景**：FSRS 判 D=7（需要 3 方向），但此时 TimeBudget 只剩 800ms（只够 2 方向）。谁胜出？

**修正方案**：
- 明确规定 TimeBudget 为硬约束（上限），FSRS Oracle 为建议（下限）。
- 最终方向数 = `min(FSRS.recommend(), TimeBudget.cap())`。
- 在 01 和 05 中交叉引用并说明优先级。

---

### ⚠️ E018 — TimeBudget 方向数阈值内部不一致 (新发现)

| 字段 | 内容 |
|------|------|
| **严重度** | **中危** |
| **涉及文档** | 05 |

`05-time-budget.md` 同一文档内有两个互相矛盾的方向数阈值表：

**Rust 伪代码** (§一 `direction_count()`)：
```rust
0..=500     => 1,
501..=2000  => 2,
2001..=8000 => 3,
_           => 4,
```

**分时分配表** (§三「动态调整」)：
```
剩余 >2s:    方向数 = 4
剩余 1-2s:   方向数 = 3
剩余 0.5-1s: 方向数 = 2
剩余 <0.5s:  方向数 = 1
```

**矛盾**：Rust 代码中剩余 >8s 才给 4 方向，但表格中说 >2s 就给 4 方向。差 4×。

**修正方案**：
- 二选一后统一。推荐采用 Rust 伪代码版本（更细粒度：4 级），因此 FAST 模式 (3s) 下方向数为 3 而非 4，符合「FAST 至多 2 方向」的软上限约束。
- 在表格中更新为 Rust 伪代码的阈值。

---

### ⚠️ E011 — L1.5 工具缓存零说明

| 字段 | 内容 |
|------|------|
| **严重度** | **中危** |
| **涉及文档** | 04 |

`04-cache-optimization.md` 的六层级联表中列出了 L1.5：

| 层级 | 匹配方式 | 延迟 | FSRS 控制 | 命中率目标 |
|:----:|---------|:----:|-----------|:---------:|
| L1.5 | 工具缓存 (hash) | <1ms | TTL 1h | 5% |

但：
- 未解释「工具缓存」是什么（function calling 结果？搜索 API 响应？MCP 工具返回？）
- 未说明 TTL 1h 的依据
- 除 04 外任何文档都没有提及

**修正方案**：
- 在 04 中补充定义：工具缓存 = 对确定性工具调用结果（如 `read_file`、`grep`）按 (tool_name, params_hash) 做精确匹配缓存，TTL 取决于工具的可变性（文件内容 30s、API 文档 1h）。
- 若尚未设计完整，标注 `[待设计]`。

---

### ⚠️ E012 — 缓存层与漏斗层的层级映射缺失

| 字段 | 内容 |
|------|------|
| **严重度** | **中危** |

`00-core-architecture.md` 的四层漏斗中，判定层（Layer 0）被描述为包含 L0 Hash → L0.5 Intent → L1 Semantic → FSRS Oracle。但 `04-cache-optimization.md` 的 L1.5 和 L2 缓存处于漏斗的哪一层？是判定层、预热层、还是生成层的附属？

- L1.5（工具缓存）似乎应在判定层内（<1ms，不涉及推理）
- L2（语义+场景标签）也在判定层（<10ms）
- L3a（云端属性缓存）的归属更模糊

**修正方案**：
- 在 `00-core-architecture.md` 或 `04-cache-optimization.md` 中增加「缓存-漏斗映射表」：

| 缓存层 | 所属漏斗层 | 说明 |
|:------:|:---------:|------|
| C0 / C0.5 / C1 / C1.5 / C2 | Layer 0 判定层 | 全部在 10ms 内完成 |
| C3a (云端) | Layer 1 预热层 | 异步预取，不阻塞 |

---

### ⚠️ E013 — KNN 冷启动默认值过于乐观

| 字段 | 内容 |
|------|------|
| **严重度** | **中危** |
| **涉及文档** | 01、known-defects |

`01-fsrs-oracle.md` 伪代码：
```rust
if neighbors.is_empty() { return 5.0 }
```

D=5.0 映射到 `FastGenerateWithSearch(500t)`，即跳过 Phase 1a 直接带搜索生成。对于完全未知的查询，这是一个偏乐观的策略。

`appendices/known-defects.md` 确认了此问题（缺陷八），缓解措施包括「首次请求强制走 DEEP」。但这个缓解措施与 01 的默认值 5.0 矛盾——如果首次请求强制走 DEEP，那 KNN 返回 5.0 后应路由到 DEEP 而非 FastGenerateWithSearch。

**修正方案**：
- 在 `01` 中增加冷启动分支：`if cold_start { return DeepPath }`，与 known-defects 的缓解措施对齐。
- 或者将默认值设为 6.5（映射到 MultiDirection(3)），更保守。

---

### ⚠️ E014 — 投机解码收益数字过于乐观

| 字段 | 内容 |
|------|------|
| **严重度** | **低危** |
| **涉及文档** | 03、07 |

两处均声称投机解码「节省 ~40% 推理时间」。在 draft model (1.5B) 与 target model (7B) 差距 4.7× 的情况下，典型接受率约 60-70%，对应节省约 25-35%。40% 是上限而非典型值。

**修正方案**：改为「节省 25-40% 推理时间（取决于 draft-target 对齐度）」。

---

---

## 六、文档结构问题（低危）

### 💡 E015 — 08 号文档与 04 号文档职责重叠

`08-three-layer-memory.md` §四谈论的是缓存命中后的路径选择（L0/L0.5/L1 缓存命中 → 不经过记忆系统），这属于缓存与记忆的**集成**逻辑。该内容更适合放在 `04-cache-optimization.md`（作为缓存-记忆集成一节），或放在 `00-core-architecture.md`（作为漏斗路径一节）。

**修正**：将 08 §四的集成逻辑移至 00 或 04，08 专注记忆槽位生命周期。

---

### 💡 E016 — Phase 0 在新架构中消失但无说明

旧架构（`old-arch-reference.md`）有明确的 Phase 0：「缓存检查 + RAG 检索 → 计算 R_cache, S_model, t₀, D_task」。新架构将此功能吸收到 Layer 0 判定层（FSRS Oracle），但未在任何文档中说明 Phase 0 的去向。

**修正**：在 00 或 01 中增加一行：「旧架构的 Phase 0 已合并到 FSRS Oracle 的 Step 1-3 中，不再单独编号。」

---

### 💡 E017 — 术语表缺失

当前 17 个文档共使用核心术语约 40 个（R_cache、D_task、stability、EMA prior、KV Prefix、投机解码、Tier-1/2、Early Term 等），分布在多处定义，无统一术语表。

**修正**：在 README 末尾或新建 `appendices/glossary.md` 提供术语表。

---

## 七、修正优先级汇总

| 编号 | 问题 | 严重度 | 建议顺序 |
|:----:|------|:------:|:-------:|
| E002 | L1/L2/L3 命名冲突 | 🔴 高危 | **1** |
| E004 | Phase 1a 延迟数字矛盾 | 🔴 高危 | **1** |
| E001 | 06-auto-think.md 缺失 | 🔴 阻断 | **2** |
| E005 | Phase 3 时间预算 1ms vs 2s | 🔴 高危 | **2** |
| E006 | 请求分布百分比不一致 | 🟠 中危 | **3** |
| E010 | 方向数双重控制无优先级 | 🟠 中危 | **3** |
| E011 | L1.5 工具缓存零说明 | 🟠 中危 | **3** |
| E018 | 05-TimeBudget 方向数阈值内部矛盾 | 🟠 中危 | **3** |
| E012 | 缓存-漏斗层级映射缺失 | 🟠 中危 | **4** |
| E013 | KNN 冷启动默认值 | 🟠 中危 | **4** |
| E003 | Phase 5 编号跳跃 | 🟠 中危 | **5** |
| E007 | "宽松"用词错误 | 🟡 低危 | **6** |
| E008 | R 术语混用 | 🟡 低危 | **6** |
| E009 | FSRS 公式简化 | 🟡 低危 | **6** |
| E014 | 投机解码收益数字 | 🟡 低危 | **6** |
| E015 | 08/04 职责重叠 | 🟡 低危 | **7** |
| E016 | Phase 0 去向 | 🟡 低危 | **7** |
| E017 | 术语表缺失 | 🟡 低危 | **7** |

---

## 八、修复检查清单（2026-05-21 最终更新）

```
✅ E002: 为缓存/漏斗/记忆三体系重命名前缀 (C- / Stage- / M-) — done 2026-05-15
✅ E004: 重算全部延迟数字, 基于真实硬件 tok/s — done 2026-05-15
✅ E001: 新建 06-auto-think.md — done 2026-05-21
✅ E005: 统一 Phase 3 时间预算为 2s — done 2026-05-15
✅ E006: 统一请求分布百分比, 显式标注基数 — done 2026-05-15
✅ E010: 在 01 和 05 中明确 TimeBudget 硬约束优先 — done 2026-05-15
✅ E011: 在 04 中补充 L1.5 工具缓存定义 — done 2026-05-15
✅ E018: 统一 05 中 Rust 伪代码与表格的方向数阈值 — done 2026-05-15
✅ E012: 增加缓存-漏斗映射表 — done 2026-05-15
✅ E013: KNN 冷启动对齐 known-defects 缓解措施 (默认 8.0→DeepPath) — done 2026-05-15
✅ E003: 统一 Phase 5 命名 (Phase-Synth) — done 2026-05-15
✅ E007: 修正"宽松"→"严格" — done 2026-05-15
✅ E008: 统一 R_cache 术语 — done 2026-05-15
✅ E009: 注明 FSRS 公式简化 — done 2026-05-15
✅ E014: 修正投机解码收益为 25-40% — done 2026-05-15
✅ E015: 移动 08§四 集成逻辑 (添加术语说明+前缀) — done 2026-05-15
✅ E016: 补充 Phase 0 去向说明 — done 2026-05-15
⚠️ E017: 术语表已通过 doc/00 §〇 提供，后续可扩展为 appendices/glossary.md
✅ E019: 新增跨项目实现参考文档 — done 2026-05-14

### 2026-05-21 版本更新

✅ N1: Phase 1a 时间/token 矛盾 — 降低 max_tokens 200→80, 预算 500ms→1.5s (doc/00/02/05/09)
✅ N2: FAST/DEEP 占比 85/15→50/5 统一 (doc/00/02)
✅ N3: list_executions() DashMap 编译通过 — 从缺陷列表移除 (doc/10)
✅ N4: doc/10 重复编号 ⑥→⑧ (doc/10)
✅ N5: doc/01 伪代码补充 C0.5 缺失步骤 (doc/01)
✅ N6: doc/09 S0 依赖声明更新 (doc/09)
✅ G1: Self-Check 门控协议 → doc/00 §七
✅ G2: MCP 工具集成 → doc/13-mcp-tool-integration.md
✅ G3: A* 调度器 + Slot 管理 → doc/14-scheduler-slot.md
✅ G5: Phase 3a/3b 拆分 → doc/03
✅ G6: C1.5 工具缓存细则 → doc/04
✅ G7: KV Cache 实现细节 → doc/07
✅ G8: AutoThink 5 因子模型 → doc/06-auto-think.md

✅ B1: FSRS_speed_first_architecture.md 与 doc/ 时间目标矛盾 — 添加免责声明+交叉引用
✅ B2: AGENTS.md 是 agent2 复制品 — 重写项目结构+构建命令为 agent4
✅ M5: 根 README 列出不存在的 src/main.rs → 修正为 lib.rs
✅ L8: ERRATA 中"12 个文档"计数错误 → 修正为 14 个

### 2026-05-22 代码-文档一致性修复

✅ C1: AGENTS.md 模块结构严重过时 → 重写，反映当前实际源码结构（含 pipeline/task/auto_think/oracle/knn/intent_normalizer/openai/ws/utils）
✅ C2: C1 语义缓存硬编码 c1_hit=false → IntentNormalizer.lookup_detail() 新增 is_c1/is_c1_near_miss 字段，StageRouter 现在区分 C0.5/C1/C1-near-miss
✅ C3: execute_flow() 硬编码 ExecutionMode::Fast → AppState 新增 mode 字段，execute_flow 接收 mode 参数
✅ C4: predict() 签名与 doc/00 不一致 → 更新 doc/00 签名文档，增加 estimated_difficulty 参数说明
✅ C5: FsrsOracle 注释声称三重角色但只实现 Oracle → 重写模块注释，标记 Preheater/Evictor 为 Planned (NOT YET IMPLEMENTED)
✅ C6: Scenario::Unknown 漏掉 AutoThink::new() 查找表 → 添加到遍历列表
✅ C7: compute_r() 忽略 _w 参数无注释 → 添加详细文档说明简化公式理由和 _w 保留原因
✅ C8: README.md Current Implementation 表格过时 → 更新文件列表、行数、新增 pipeline/task 模块
✅ C9: FSRS_speed_first_architecture.md 早期设计稿未标注 → 添加免责声明和交叉引用
✅ L9: doc/README.md python/ 目录描述不全 → 扩充文件清单
✅ L10: doc/00 "详见 README.md" 指代模糊 → 指定完整路径
```

### 💡 E019 — 缺少跨项目实现参考（新增）

| 字段 | 内容 |
|------|------|
| **严重度** | **低危（功能前瞻）** |
| **涉及文档** | README.md, 00-core-architecture.md, AGENTS.md |

**现象**：agent4 与 `agent/`（neg.schedule 工作流引擎）、`agent2/`（MCP 工具 + Phase 管道）、`agent3/`（速度优先架构）、`MiroThinker/`（多智能体辩论）之间存在大量的可复用设计，但各文档未交叉引用。

**修正方案**：已完成。
- `README.md` 已增加「外部库可行性评估」和「跨项目实现参考」两章
- `doc/README.md` 已增加「跨项目实现参考」表格
- 后续新增功能前，应先在对应外部项目中搜索参考实现

---

## 附：审阅方法说明

- 对全部 17 个 .md 文件做全文读取
- 交叉 grep 关键词（L0/L1/L2/L3、R_cache、D_task、AutoThink、Phase、tok/s、ms、方向数）定位跨文档引用
- 对每个百分比做基数溯源，对每个时间数字做 tok/s × token_count 反向核算
- 对伪代码做路径覆盖检查（冷启动分支、超时分支、阈值边界）
