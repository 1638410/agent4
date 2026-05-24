# 核心架构：四层漏斗 + FAST/DEEP

> 所有设计围绕一个目标：**让 50%+ 的请求在 <10ms 内零推理返回。**

---

## 〇、术语约定

agent4 文档使用三套独立的层级命名体系，**严禁混用**：

| 体系 | 前缀 | L0 | L1 | L2 | L3 | 定义文档 |
|------|:----:|----|----|----|----|---------|
| **漏斗层** (Stage) | `Stage-` | 判定层 | 预热层 | 生成层 | 后处理层 | `doc/00` |
| **缓存级联** (Cache) | `C-` | Hash精确 | 语义cosine | 语义+场景 | 云端属性 | `doc/04` |
| **记忆体系** (Memory) | `M-` | 工作记忆 | 缓存RAG | 归档 | — | `doc/08` |

> 本文件（00）聚焦漏斗层架构。文中 `Layer 0/1/2/3` 指的是 **Stage-0/1/2/3**。
> 当涉及缓存或记忆层级时，会显式使用 `C-` 或 `M-` 前缀。

---

## 一、四层漏斗

```
请求进入
  │
  ▼
┌─────────────────────────────────────────────────────────┐
│ Layer 0: 零推理判定层 (0-5ms)                            │
│ ┌──────────┐ ┌──────────┐ ┌──────────┐ ┌────────────┐ │
│ │L0 Hash   │→│L0.5 意图 │→│L1 语义   │→│FSRS 预言机 │ │
│ │精确匹配  │ │归一化    │ │cos>0.92  │ │R_cache 预判│ │
│ └──────────┘ └──────────┘ └──────────┘ └────────────┘ │
│ 命中任一 → 直接返回 (0 推理 token)                        │
└──────────────────────────┬──────────────────────────────┘
                           │ 未命中
                           ▼
┌─────────────────────────────────────────────────────────┐
│ Layer 1: 预热层 (5-500ms, 异步不阻塞)                    │
│ ┌──────────────┐ ┌──────────────┐ ┌──────────────────┐ │
│ │FSRS 预取方向 │ │搜索 Tier-1   │ │KV Prefix 预热    │ │
│ │EMA top-2     │ │3条摘要<200t  │ │共享前缀 prefill  │ │
│ └──────────────┘ └──────────────┘ └──────────────────┘ │
│ 全部异步，不阻塞 Layer 2 的启动                            │
└──────────────────────────┬──────────────────────────────┘
                           │
                           ▼
┌─────────────────────────────────────────────────────────┐
│ Layer 2: 生成层 (FAST 50ms-3s / DEEP 0.5s-25s)          │
│                                                          │
│  ┌─ FAST 路径 (默认) ──────────────────────────────────┐ │
│  │ Phase 1a: 单次回答 (80t) → 微自评                      │ │
│  │   → D_task < 4.0 → 返回   [~50% of FAST 在此终止]      │ │
│  │ Phase 1b-FAST: 2方向 (100t/dir) + Early Term           │ │
│  │ Phase 2-FAST: 云端快速 guide (<300t)                    │ │
│  │ Phase-Synth: 简单合成 (150t)  [注：对应全流程 Phase 5]  │ │
│  └────────────────────────────────────────────────────┘ │
│                                                          │
│  ┌─ DEEP 路径 (--deep 参数) ──────────────────────────┐ │
│  │ Phase 1a → 1b-DEEP (4方向) → 1c (分支对战+交叉)    │ │
│  │ → Phase 2 (云端教练) → Phase 3 (FSRS 收敛)         │ │
│  │ → Phase 4 (云端求解) → Phase 5 (完整合成)            │ │
│  └────────────────────────────────────────────────────┘ │
└──────────────────────────┬──────────────────────────────┘
                           │
                           ▼
┌─────────────────────────────────────────────────────────┐
│ Layer 3: 后处理层 (1-500ms)                              │
│ ┌───────────┐ ┌───────────┐ ┌──────────┐ ┌──────────┐  │
│ │格式化     │ │缓存写回   │ │FSRS 更新 │ │SSE 流式  │  │
│ │<1ms      │ │L0+L1 异步 │ │异步      │ │首字节<100│  │
│ └───────────┘ └───────────┘ └──────────┘ └──────────┘  │
└─────────────────────────────────────────────────────────┘
```

---

## 二、FSRS 预言机：零推理预判

传统 FSRS 只做缓存淘汰。本架构让 FSRS 成为**零推理判定引擎**：

> **新设计**：`doc/12-fsrs-cache-clustering.md` 将 FSRS 遗忘曲线应用于缓存聚类淘汰，
> 将「输入分布的热点」映射为「高稳定性 S」，实现缓存内容向当前高频输入分布的自适应对齐。

```
FSRS Oracle.predict(query_emb, c0_hit, c1_hit, c1_near_miss, scenario, is_cold_start, estimated_difficulty) → PredictedAction

> ⚠️ **代码对齐**: 实际签名是 `predict(&self, query_emb: &[f32], c0_hit: bool, c1_hit: bool, c1_near_miss: bool, scenario: &str, is_cold_start: bool, estimated_difficulty: f32) → PredictedAction`（7 参数，同步方法）。见 `src/fsrs/oracle.rs`。
> 注意：c0_hit / c1_hit / c1_near_miss 参数由 `StageRouter` 在调用 Oracle 前根据缓存查询结果传入。当 `StageRouter` 已在 Step 1-3 处理了缓存命中时，这三个参数均为 false，Oracle 只负责 Step 4-5 的难度评估和路由决策。

Step 1: C0 Hash 匹配 (0.1ms) — `NgramCache.get()`
  → 命中 → 🟢 直接返回 (confidence=0.98)

Step 2: C0.5 意图归一化 + C1 语义匹配 — `IntentNormalizer.lookup_detail()`
  → C0.5: 语义等价查询命中 (cos > 0.88, R_cluster > 0.85) → 🟢 返回 (confidence=0.95)
  → C1: cosine > 0.92 + R > 0.9 → 🟢 返回缓存 (confidence=0.92)
  → C1 near-miss: cosine > 0.85 + R > 0.7 → FastGenerateWithHint

Step 3: KNN 难度预判 (2ms)
  → 找 5 个最相似历史查询 → 取 D_task 加权中位数
  → 结合 AutoThink 规则分类

Step 4: 综合决策
  D < 3.0 → FastGenerate (200 tokens)
  D 3-5   → FastGenerateWithSearch (500 tokens)
  D 5-6   → MultiDirection (2方向, 200 tok/dir)
  D 6-8   → MultiDirection (3方向, 250 tok/dir)
  D > 8   → DeepPath (4方向, 300 tok/dir)
```

---

## 三、FAST / DEEP 双模式

| 维度 | FAST (默认) | DEEP (--deep) |
|------|:-----------:|:-------------:|
| 硬时限 | **3s** | **30s** |
| 适用请求 | ~50% | ~5% |
| 缓存阈值 | cos>0.92, R>0.9 | cos>0.85, R>0.7 |
| Phase 1a | ✅ max 80t | ✅ max 300t |
| Phase 1b | 2方向, max 100t/dir | 4方向, max 300t/dir |
| Phase 1c | ❌ 跳过 | ✅ 分支对战+交叉讨论 |
| Phase 2 | 快速 guide <300t | 完整教练+双模型审核 |
| Phase 3 | ❌ 跳过 | ✅ FSRS 收敛+提示词演化 |
| Phase 4 | ❌ 跳过 | ✅ 云端深度求解 |
| Phase-Synth | 简单合成 <150t | — |
| Phase 5 | — | 完整合成+SelfCheck |
| 微自评 | ✅ (15t, ~300ms) | ✅ (15t, ~300ms) |
| Early Term | conf>0.85 | conf>0.9 |
| 搜索 | Tier-1 预取 | Tier-1 + Tier-2 |
| 投机解码 | ❌ | ✅ |
| 输出 | 流式 (首字节<100ms) | 流式 (首字节<100ms) |

---

## 四、速度目标分解

> **基数说明**：以下百分比基数为「全部请求」（缓存命中 + 推理层）。缓存层与推理层的分界即 Layer 0 判定层。

```
请求分布 (占全部请求):

  ── 缓存层 (Layer 0) ──
  L0/L0.5 缓存命中:        25%  │  <1ms       } 
  L1 语义缓存命中:          15%  │  <10ms      }  40% 零推理返回
  L1.5 工具缓存命中:         5%  │  <1ms       }
  ── 推理层 (Layer 2) ──
  Phase 1a 终止 (FAST):     25%  │  <1.5s     }  50% FAST 终止
  Phase 1b-FAST 终止:       18%  │  <2.5s     }
  Phase 2-FAST 终止:         7%  │  <3s
  ── DEEP ──
  DEEP 全流程:               5%  │  <30s
  ────────────────────────────────────────────
  总计: 100%
  缓存总命中率:  45% (L0+L0.5+L1+L1.5)
  推理层命中率:  50% (FAST 终止)
  DEEP 占比:      5%
  加权平均延迟: ~1.3s
  P95: <3s
  P99: <30s
```

**30 秒硬预算分配 (DEEP 模式)**:

```
判定层:    0-5ms
预热层:    5-500ms    (与生成层重叠)
生成层:    500-25000ms (全部 Phase)
后处理层:  25000-30000ms
超时:      30000ms     截断，返回已有最佳结果
```

---

## 五、相比原架构的关键变化

> **Phase 0 去向**：原架构（见 `appendices/old-arch-reference.md`）的 Phase 0「缓存检查 + RAG 检索」已合并到 FSRS Oracle 的 Step 1-3 中，不再单独编号。新架构以 Stage-0 判定层完成原 Phase 0 的全部功能。

| 变化 | 原架构 (质量优先) | 本架构 (速度优先) |
|------|:---------------:|:---------------:|
| FSRS 角色 | 缓存淘汰 + 提示词过期 | **预言机 + 预热器 + 淘汰器** |
| 默认路径 | 4 方向 + 交叉讨论 | **FAST: 1a→1b-FAST→返回** |
| 最长路径 | 默认可达 | **需要 `--deep` 参数** |
| 方向数 | 固定 4 | **动态 1-4** (TimeBudget 决定) |
| 缓存命中目标 | ~30% | **>50%** |
| Intent 归一化 | 无 | **L0.5 新增** |
| Difficulty 预判 | D_task(推理后) | **KNN 预判 + AutoThink 规则** |
| 缓存刷新 | 被动过期 | **FSRS 主动刷新** |
| 预热 | 无 | **转移概率 + KV Prefix 预取** |
| 硬时限 | 无 | FAST 3s / DEEP 30s |
| 远程实现参考 | ❌ | agent2 (Phase 管道), agent (工作流), MiroThinker (辩论) |

--- 

## 六、跨项目实现路径

本架构的实现可以参考同级项目中的现有代码：

| 功能 | 外部参考 | 实现路径 |
|------|---------|---------|
| Phase 1b 多方向并行 | `ai/agent2/docs/architecture.md` | FlowEngine 新增 DebateNode |
| Phase 1c 交叉讨论 | `ai/MiroThinker/` multi-agent debate | 方向摘要交换 + 修正 |
| Phase 2 云端教练 | `ai/agent2/docs/architecture.md` | 双模型审核 + prompt 优化 |
| MCP 工具集成 | `ai/agent2/crates/search/` | 新增 search/ 模块 |
| 工作流模板变量 | `ai/agent/USAGE.md` | FlowEngine.render_template() |
| A* 调度器 | `ai/agent2/crates/routing/` | 新增 routing/ 模块 |

详见项目根 `README.md`（`ai/agent4/README.md`）「跨项目实现参考」章节。

---

## 七、Self-Check 门控协议

> **参考**：`agent2/docs/architecture.md` Self-Check Gate Protocol
> **原则**：每个 Phase 之后注入 ~40 token 的元认知自检，确定是否需要继续深入。

### 7.1 三问自检

每个 Phase 完成后，由 CPU 引擎（1.5B-Q8, ~50 tok/s）执行结构化自检：

```json
// Self-Check 输出格式
{
  "can_answer": true,
  "confidence": 0.85,
  "worth_it": true,
  "should_continue": false,
  "reasoning": "单次回答已覆盖所有要点，无需继续分析"
}
```

| 问题 | 含义 | 决策影响 |
|------|------|---------|
| **能答了吗** (can_answer) | 当前信息是否足够给出有信心的回答？ | can_answer=false → 进入下一 Phase |
| **值吗** (worth_it) | 这一步的 token 开销换来了有效增量吗？ | worth_it=false → 跳过后续 Phase |
| **继续吗** (should_continue) | 是否需要进入下一个推理阶段？ | should_continue=false → 终止 |

### 7.2 Phase 级决策表

| Phase | Self-Check 决策 | 下一步 |
|:-----:|-----------------|--------|
| Stage-0 (缓存) | 命中 + R > 阈值 → 🟢 直接返回 | ~45% 终止 |
| Phase 1a | can_answer && confidence ≥ 0.9 → 🟢 返回 | ~50% of FAST 终止 |
| Phase 1a | otherwise → Phase 1b | 需多方向分析 |
| Phase 1b-FAST | can_answer && confidence ≥ 0.85 → 🟢 返回 | ~36% of FAST 终止 |
| Phase 1b-FAST | otherwise → Phase 2-FAST | 需云端快速 guide |
| Phase 1b-DEEP | can_answer → Phase 5 | 跳过 1c/2/3/4 |
| Phase 1c | 方向收敛 (std(conf) < 0.15) → Phase 5 | 交叉讨论已解决分歧 |
| Phase 1c | 方向分歧大 → Phase 2 | 需云端教练审视 |
| Phase 2 | 教练判定 converged → Phase 5 | 本地讨论已充分 |
| Phase 2 | !converged → Phase 4 | 需云端深度求解 |

### 7.3 置信度标注

| 标注 | 阈值 | 含义 |
|:----:|------|------|
| 🟢 | ≥ 0.9 | 高置信度，可直接返回 |
| 🟠 | 0.5 ~ 0.9 | 中等置信度，标注不确定性 |
| 🔴 | < 0.5 | 低置信度，必须继续或诚实承认不足 |

### 7.4 Self-Check 开销

- Token 消耗：~40 tokens / Phase
- 延迟：~300ms (CPU 15 tokens @ 50 tok/s + prefill)
- 相比跳过 Self-Check 直接进入下一 Phase 的 token 浪费，含 Self-Check 的累积 token 优化约 30-50%

