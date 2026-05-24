# DEEP 路径：`--deep` 模式（≤30s，完整 5 阶段）

> **设计定位**：复杂推理、分支对战、云端教练、完整记忆迭代。
> 默认不开启，用户需要显式传 `--deep` 参数。

---

## 一、时间线

```
T=0-5ms     同 FAST 判定层 (但缓存阈值更宽容)
T=5-500ms   同 FAST 预热层 + (额外预热 4 方向 + Tier-2 搜索)
T=5ms-8s    Phase 1a + 1b-DEEP (4方向, KV Prefix 4 slot)
T=8s-12s    Phase 1c (分支对战 + 交叉讨论)
T=12s-18s   Phase 2 (云端教练 + 双模型审核)
T=18s-20s   Phase 3 (FSRS 收敛 + 提示词演化)
T=20s-25s   Phase 4 (云端深度求解, 如 D_task > 7)
T=25s-30s   Phase 5 (完整合成 + SelfCheck 标注)
T=30s       硬截止，返回已有最佳结果
```

---

## 二、Phase 1b-DEEP：4 方向 + KV Prefix 复用

```
输入: query, 搜索摘要 (Tier-1 + Tier-2)
输出: 4 个 DirectionResult

流程:
  1. KV Prefix 共享前缀 prefill (4 slot)
  2. 4 方向并行生成 (max 300t/dir):
     方向 0: direct_answer  (temperature 0.5)
     方向 1: step_by_step   (temperature 0.3)
     方向 2: critical_check (temperature 0.4)
     方向 3: diverse_perspective (temperature 0.8)
  3. 每方向完成 → 微自评 (15t) → 更新 t, D_task
  4. Early Term 更严格: conf > 0.9 才停 (FAST 是 0.85)，因后续还有 Phase 1c/2/3/4 可继续优化
  5. 搜索注入: Tier-1 作为 prompt 前缀, Tier-2 作为独立方向
```

## 三、Phase 1c：分支对战 + 交叉讨论

```
输入: 4 个 DirectionResult
输出: 4 个 RevisedResult (修正后)

对战:
  方向间两两交换"判断结果+推理摘要 (≤30t)"
  每对: A 评价 B 的推理 → 胜者保留，败者采纳补丁
  对战结果 → 转化为微自评 rating (胜=3, 败=2)

交叉讨论:
  每方向阅读其他方向的视角 → ≤40t 修正输出
  融合全部方向 → 共识判断

信息冗余检测:
  利用关键词重叠 > 50% 标记冗余方向
  冗余方向在 Phase 5 中权重降低
```

## 四、Phase 2：云端教练

```
条件: D_task > 5.0
输出: prompt_improvements + direction_quality + 新方向建议

双模型审核:
  - 本地模型 + 云端模型并行
  - 云端角色: 教练，不直接求解
  - 输出:
    · 方向质量评分 (每个方向 1-10)
    · prompt 改进建议
    · 是否需要增加/删除方向
    · 场景标签建议
```

## 五、Phase 3：FSRS 收敛 + 提示词演化

> **Phase 3 拆分为两个子阶段**（参考 `agent2/docs/architecture.md`）：
> - **3a (同步)**：FSRS 权重实时收敛（<1ms，确保当前请求即受益）
> - **3b (异步)**：提示词演化 + 持久化（不阻塞响应）

### Phase 3a：实时权重收敛（同步，<1ms）

```
FSRS 权重收敛 (<1ms):
  · 方向最终权重 = α × S⁺ + (1-α) × EMA全局先验
  · α = min(当前场景请求数 / 20, 1.0)
  · 新场景 α=0 → 完全信任 EMA 全局先验
  · 老场景 α=1 → 完全信任本场景 S⁺
  · 权重变化立即反映在 Phase 5 的方向汇总中
```

### Phase 3b：提示词演化 + 持久化（异步，不阻塞响应）

```
提示词移动规则 (只移动，不删除):
  P⁺(正向) 对战胜率 < 0.4 → 降为 P⁰(中庸)
  P⁰(中庸) 被 ≥2 分支标记误导 → 降为 P⁻(负面)
  P⁻(负面) 对战胜率 > 0.5 → 升为 P⁰
  P⁰(中庸) 对战胜率 > 0.7 → 升为 P⁺

持久化操作 (tokio::spawn):
  · 写入场景文件
  · 更新 FSRS 参数到持久存储
  · 更新方向权重 EMA 先验表
```

## 六、Phase 4：云端深度求解

```
条件: D_task > 7.0 且云端可用
作用: 作为最后的深度求解手段

投机解码:
  CPU draft 200 tokens → GPU verify
  节省 25-40% 推理时间（取决于 draft-target 对齐度）
```

## 七、Phase 5：完整合成

```
综合所有方向 (融合权重 × 修正输出):
  · 最终答案 = Σ(weight_i × direction_output_i)
  · SelfCheck 质量标注 (🟢/🟠/🔴)
  · 持久化: L1 增量保存 → L2 周期性全量 → L3 日归档
```
