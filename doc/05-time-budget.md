# TimeBudget：硬时钟预算控制器

> **时间预算是硬约束。** 超时截断，返回已有最佳结果。

---

## 一、核心设计

```rust
struct TimeBudget {
    start: Instant,
    mode: ExecutionMode,   // FAST(3s) / DEEP(30s)
    phase_times: HashMap<Phase, Duration>,
}

enum ExecutionMode {
    Fast { deadline: Duration },   // 默认 3s
    Deep { deadline: Duration },   // 默认 30s
}

impl TimeBudget {
    /// 剩余时间
    fn remaining(&self) -> Duration { ... }

    /// 某个 Phase 是否还有时间执行？
    fn can_execute(&self, phase: Phase, estimated_ms: u64) -> bool {
        self.remaining() > Duration::from_millis(estimated_ms)
    }

    /// 当前应使用的方向数（根据剩余时间动态调整）
    fn direction_count(&self) -> usize {
        match self.remaining().as_millis() {
            0..=500     => 1,    // 只够 1 个方向
            501..=2000  => 2,    // 2 方向
            2001..=8000 => 3,    // 3 方向
            _           => 4,    // 需要 --deep
        }
    }

    /// 当前应使用的 max_tokens（根据剩余时间动态调整）
    fn max_tokens_for_direction(&self, tps: f32) -> u32 {
        let gen_time_ms = self.remaining().as_millis_f32() * 0.8;  // 留 20% 给后处理
        let tokens = (gen_time_ms / 1000.0 * tps) as u32;
        tokens.clamp(50, 500)
    }
}
```

---

## 二、分时分配

### FAST 模式 (3s)

| 阶段 | 预算 | 累积 |
|------|:---:|:----:|
| 判定层 | 5ms | 5ms |
| Phase 1a (含微自评) | 1.5s | 1.505s |
| Phase 1b-FAST | 1.0s | 2.505s |
| Phase 2-FAST | 300ms | 2.805s |
| 后处理 (含 Phase-Synth) | 195ms | **3.0s ✅** |

### DEEP 模式 (30s)

| 阶段 | 预算 | 累积 |
|------|:---:|:----:|
| 判定层 | 5ms | 5ms |
| 预热层 | 500ms | 505ms |
| Phase 1a + 1b | 8s | 8.505s |
| Phase 1c | 4s | 12.505s |
| Phase 2 | 6s | 18.505s |
| Phase 3 | 2s | 20.505s |
| Phase 4 | 5s | 25.505s |
| Phase 5 | 3s | 28.505s |
| 后处理 | 1.5s | **30.0s ✅** |

---

## 三、动态调整

> **方向数优先级**：TimeBudget 为**硬约束（上限）**，FSRS Oracle 为**建议（下限）**。
> 最终方向数 = `min(FSRS.recommend(), TimeBudget.cap())`。
> 详见 `doc/01-fsrs-oracle.md` Step 5 的 FSRS 建议表。

```
TimeBudget 实时影响 (与 §一 direction_count() Rust 伪代码一致):

  剩余 > 8s:   方向数 = 4,  max_tokens = 500
  剩余 2-8s:   方向数 = 3,  max_tokens = 300
  剩余 0.5-2s: 方向数 = 2,  max_tokens = 150
  剩余 < 0.5s: 方向数 = 1,  max_tokens = 50
                     ↓ 方向数不足时
                Early Term: conf > 0.85 立刻返回
```

## 四、超时行为

```
超时截断协议:
  1. 取消所有正在进行的 API 调用
  2. 取当前已有最佳结果 (conf 最高的)
  3. 标注 🟠 "部分完成"
  4. SSE 流式输出剩余部分 (快速结束)
  5. 后台异步完成剩余优化 (不阻塞用户)

不做什么:
  - 不等待慢方向
  - 不重试失败调用
  - 不尝试云端降级
```
