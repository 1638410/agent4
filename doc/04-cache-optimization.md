# Cache 极限优化：50%+ 请求零推理

> **缓存是第一加速器。** 六层级联 + 意图归一化 + FSRS 主动刷新 = 零推理命中率 > 50%。

---

## 一、六层缓存级联

### 术语说明

- **C0 (Hash)**: 对 (model_id, system_prompt_hash, user_query_hash) 做精确哈希匹配
- **C0.5 (Intent)**: 意图归一化，语义等价查询共享缓存（见 §六）
- **C1 (Semantic)**: 对 query embedding 做 cosine ≥ 0.92 匹配
- **C1.5 (Tool)**: 确定性工具调用结果缓存。对 (tool_name, params_hash) 做精确匹配。TTL 取决于工具可变性：文件内容 30s、API 文档 1h、搜索 5min。与 MCP 工具集成联动（见 `ai/agent2/crates/search/`）
- **C2 (Scenario)**: 语义 + 场景标签联合匹配，用于不同场景下同一 query 的不同答案
- **C3a (Cloud)**: 云端大模型返回的推断性属性缓存（如 difficulty、scenario 标签），异步预取不阻塞

### 缓存-漏斗映射

| 缓存层 | 所属漏斗层 | 说明 |
|:------:|:---------:|------|
| C0 / C0.5 / C1 / C1.5 / C2 | Stage-0 (判定层) | 全部在 <10ms 内完成，零推理 |
| C3a (云端) | Stage-1 (预热层) | 异步预取，不阻塞 Stage-2 |

详情见 `doc/00-core-architecture.md` 四层漏斗。

| 层级 | 匹配方式 | 延迟 | FSRS 控制 | 命中率目标 |
|:----:|---------|:----:|-----------|:---------:|
| C0 | Hash 精确匹配 | **<0.1ms** | R_cache > 0.95 | 15% |
| C0.5 | 意图归一化匹配 | **<2ms** | R_cluster > 0.85 | 10% |
| C1 | 语义 cosine > 0.92 | **<5ms** | R_cache > 0.9 | 15% |
| C1.5 | 工具缓存 (hash) | **<1ms** | TTL 1h | 5% |
| C2 | 语义 + 场景标签 | **<10ms** | R_cache > 0.8 | 5% |
| C3a | 云端属性缓存 | **<10ms** | R > 0.85 | — |

> **术语说明**：缓存层使用 `C-` 前缀（C0/C0.5/C1/C1.5/C2/C3a），以区别于漏斗层 `Stage-` 和记忆层 `M-`。
> 命中率目标为占全部请求的百分比。C0+C0.5+C1 = 40% 为零推理返回（<5ms）；加上 C1.5+C2 = 50% 全部缓存命中。

### C1.5 工具缓存细则

对确定性工具调用结果做精确匹配缓存。缓存键 = `hash(tool_name + canonical_json(params))`。

| 工具类别 | 缓存 TTL | 理由 |
|----------|:-------:|------|
| `code_executor` | 10 min | 代码输出可复现 |
| `web_search` | 30 min | 搜索结果有时效性 |
| `db_read_query` | 5 min | 数据可能频繁变更 |
| `db_write_query` | 不缓存 | 写操作有副作用 |
| `file_read` | 1 min | 文件可能被外部修改 |
| `file_write` | 不缓存 | 副作用操作 |
| `lint / type_check` | 10 min | 代码不变则结果稳定 |

与 MCP 工具集成联动（见 `doc/13-mcp-tool-integration.md`）。

```
请求进入
  │
  ▼
C0 Hash  ── hit + R>0.95 ──→ 🟢 返回 (0.1ms)
  │ miss
  ▼
C0.5 意图归一化 ── hit + R>0.85 ──→ 🟢 返回 (2ms)
  │ miss
  ▼
C1 语义 cosine ── hit + R>0.9 ──→ 🟢 返回 (5ms)
  │ miss
  ▼
C1.5 工具缓存 ── hit ──→ 🟢 返回 (1ms)
  │ miss
  ▼
C2 语义+场景 ── hit + R>0.8 ──→ 🟢 返回 (10ms)
  │ miss
  ▼
进入推理层
```

---

## 二、缓存写回策略

```rust
impl CascadeCache {
    /// 异步写回：不阻塞响应
    async fn writeback_async(query, result, d_task) {
        // 1. C0 写入 (同步，<0.1ms)
        self.c0.insert(hash(query), result);

        // 2. C0.5 意图归一化更新 (异步)
        tokio::spawn( self.normalizer.update(emb, result, d_task) );

        // 3. C1 写入 (异步)
        tokio::spawn( self.c1.insert(emb, result, d_task) );

        // 4. FSRS 更新 (异步)
        tokio::spawn( self.fsrs.record_review(key, rating) );
    }
}
```

---

## 三、FSRS 自适应过期阈值

> **新设计**：`doc/12-fsrs-cache-clustering.md` 将 FSRS 遗忘曲线系统性地应用于缓存聚类淘汰——
> 不是靠静态阈值，而是让每个缓存聚类维护独立的稳定性 S 和难度 D，
> 通过遗忘曲线判定「该条目未来被复用的概率」，实现动态优先级淘汰。

不同场景对缓存新鲜度的要求不同：

| 场景 | 过期阈值 | 理由 |
|------|:-------:|------|
| 代码生成 | 0.05 | 代码长期有效 |
| 数学推导 | 0.05 | 数学结论不变 |
| 事实问答 | 0.10 | 事实相对稳定 |
| 新闻分析 | 0.50 | **须最新信息** |
| 实时行情 | 0.80 | 几乎即时过期 |

```
场景阈值自动调优:
  命中率低 + 过期率高 → 阈值太高 → 降低
  过期率低 → 阈值可以调低 → 更多缓存命中
```

---

## 四、缓存冷热分层（跨 C0-C2 层级）

```
热缓存 (R > 0.7, access > 10):
  → 常驻内存 (DashMap)，涵盖 C0/C0.5/C1 命中
  → 响应时间 < 0.1ms

温缓存 (R > 0.3):
  → SSD (mmap)，涵盖 C1.5 命中
  → 响应时间 < 1ms

冷缓存 (R ≤ 0.3):
  → 压缩存储，涵盖 C2 命中
  → 响应时间 < 5ms (解压)
```

---

## 五、缓存主动刷新

```rust
/// FSRS 驱动：低频条目主动刷新 (后台)
async fn refresh_soon_expiring() {
    // 找出 R ∈ [0.1, 0.3] 且高频访问 (>5) 的缓存条目
    let expiring = cache.find(|e| {
        e.retrievability.now() > 0.1
        && e.retrievability.now() < 0.3
        && e.access_count > 5
    });

    for entry in expiring {
        // CPU 引擎轻量刷新，不占 GPU
        tokio::spawn(async {
            let fresh = cpu.chat_controlled(&entry.query, REFRESH_CTL);
            entry.content = fresh;
            entry.fsrs_state.reset_stability();
        });
    }
}
```

---

## 六、意图归一化 (C0.5)

```
同一意图不同表述 → 共享缓存:

"Rust 所有权怎么理解"       ─┐
"解释 Rust 的 ownership"    ─┤
"Rust 的 owned/borrow"      ─┤ → 同一个 IntentCluster
"What is Rust's ownership"  ─┘      ↓
                                  缓存命中 (C0.5)!
```

```rust
struct IntentCluster {
    center_emb: Vec<f32>,       // 聚类中心
    radius: f32,                // 聚类半径
    fsrs_state: FsrsState,      // 整个聚类的 FSRS 状态
    sample_count: u32,
}

// 新查询 → 找最近聚类
// cosine > radius → 命中缓存
// cosine > 0.88 && 聚类内 → 更新聚类中心 (EMA)
// 否则 → 创建新聚类
```
