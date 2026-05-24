# 原质量优先架构参考 (docs-origin)

> 原 `docs-origin/` 的 12 个文件所描述的**质量优先架构**。保留作为历史参考和设计对比。
> 当前 Python MVP 仍基于此架构实现。

---

## 一、核心差异：速度优先 vs 质量优先

| 维度 | 质量优先 (旧) | 速度优先 (新) |
|------|:------------:|:-------------:|
| 默认路径 | 4 方向 → 交叉讨论 → 云端 | Phase 1a → 1b-FAST → 返回 |
| DEEP 路径 | 默认可达 | 需 `--deep` 参数 |
| 缓存 | 次要 | **首要** |
| 方向数 | 固定 4 | 动态 1-4 |
| FSRS 角色 | 缓存淘汰 | 预言机+预热器+淘汰器 |
| SelfCheck | Phase 5 标注 | 仅 `--deep` |
| 硬时限 | 无 | FAST 3s / DEEP 30s |

## 二、原三阶段 Pipeline（DEEP路径保留）

```
Phase 0:  缓存检查 + RAG 检索 → 计算 R_cache, S_model, t₀, D_task
Phase 1a: 直接回答 → 微自评 → t₁, D_task₁
Phase 1b: 多方向并行推理 (4 方向) + 评分共识
Phase 1c: 交叉讨论 (各方向修正) + 评分共识
Phase 2:  云端教练 (仅 D_task > 5.0)
Phase 3:  FSRS 收敛 + 持久化
Phase 4:  云端深度求解 (仅 D_task > 7.0)
Phase 5:  综合合成 + 质量标注
```

## 三、原 DSR-LM 门控公式 (保留引用)

```
D_task = 3.0 + 1.5 × (1 - R_cache) + 0.5 × t / S_model

D_task < 4.0   → 🟢 返回
D_task ∈ [4,6) → Phase 1b (2-3 方向)
D_task ∈ [6,8) → Phase 1b + MCP 工具
D_task ≥ 8     → 全流程含云端
```

## 四、原评分共识 (保留引用)

```python
# 四维度评分向量 (每方向输出 JSON)
# composite = emotional × need_search × difficulty × safety
# |composite_a - composite_b| < ε → 共识
```

## 五、原文件清单

| 文件 | 内容 | 在新架构中的状态 |
|------|------|:--------------:|
| `architecture.md` | agent2 架构设计 | 历史参考 |
| `agent3-v3-design.md` | agent3 v3 最终设计 | 历史参考 |
| `three-layer-memory.md` | L1/L2/L3 记忆 | **保留在 08-three-layer-memory.md** |
| `dsr-lm-formal.md` | DSR-LM 倒用公式 | **保留在 01-fsrs-oracle.md (预言机升级)** |
| `algorithm-manual.md` | 算法配置参数 | 合并到各 doc 中 |
| `reasoning-methods.md` | 方法论 | 历史参考 |
| `project-roadmap.md` | 原实现路线图 | 被 09-roadmap.md 替代 |
| `defects-and-improvements.md` | 缺陷分析 | **保留在 appendices/known-defects.md** |
| `research-comparison.md` | 组件对比 | 历史参考 |
| `reuse-analysis.md` | 代码复用 | 历史参考 |
| `implementation-plan.md` | 实现计划 | 被 09-roadmap.md 替代 |
| `mcts-rave-algorithm.md` | MCTS 设计 | 历史参考 |

## 六、Python MVP 与原架构的关系

当前 `python/agent3_minimal.py` 实现了原架构的核心子集：

```
✅ Phase 1a 直接回答
✅ Phase 1b 4 方向并行 (asyncio.wait + FIRST_COMPLETED)
✅ Phase 1c 交叉讨论 (4 方向修正)
✅ Phase 5 合成
✅ 评分共识 (Rating.composite)
✅ 思考预算 (THINKING_BUDGET=256)
✅ 流式输出 (stream=True)

❌ FSRS Oracle (未实现)
❌ DSR 门控 (当前用关键词评分)
❌ 缓存层 (无记忆)
❌ FAST/DEEP 双路径 (未分拆)
```
