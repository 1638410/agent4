# Agent3 Feature Map

> **目录**: `ai/agent3/doc/python/FEATURES.md`  
> **日期**: 2026-05-14  
> **版本**: v2-serve

---

## 1. 项目拓扑

```
ai/agent3/
│
├── serve/                          ← 生产级  | 多上游挂载 · HTTP 调用 · 自优化
│   ├── agent3_serve.c              # main: stdin/stdout 查询循环
│   ├── agent3_core.h               # FSRS · TimeBudget · Oracle 决策引擎
│   ├── cache_ngram.h               # N-gram 三级缓存 (L0/L0.5/L1)
│   ├── model_registry.h            # 模型注册 · 标签路由 · 槽位管理
│   ├── http_client.h               # libcurl → POST /v1/chat/completions
│   ├── self_opt.h                  # 动作统计 · 阈值自适应 · FSRS rating 闭环
│   └── Makefile                    # gcc -std=c11 -Wall -O2 -lcurl -lm (零警告)
│
├── doc/                            ← 架构层  | 设计文档 · 勘误
│   ├── python/                     #   ├─ 验证区 (本目录)
│   │   ├── agent3_minimal.c        #   │   v2 逻辑原型 (模拟调用, 950行)
│   │   ├── test_agent3.c           #   │   24 项单元测试 → make test ✅
│   │   ├── bench_agent3.c          #   │   微基准 (50K次迭代) → make bench
│   │   ├── TEST-REPORT.md          #   │   完整测试报告 (6章 + 加速比表)
│   │   ├── TEST-REPORT.slides.md   #   │   Marp 幻灯片源文 (19页)
│   │   ├── slides.html             #   │   reveal.js 网页版
│   │   ├── md2reveal.py            #   │   Markdown→slides 转换器
│   │   ├── FEATURES.md             #   │ ◀ 本文件
│   │   └── Makefile                #   │   make / make test / make bench / make slides
│   │
│   ├── 00-*.md … 06-*.md           # 原始设计文档 (12篇)
│   ├── ERRATA-GUIDANCE.md          # 文档勘误 (18条目 E001~E018)
│   └── README.md                   # 文档地图
│
└── skills/                         ← 扩展层  | Agent skills
```

---

## 2. 核心特性

### 2.1 FSRS Oracle — 零推理预判决策

```
  Query ──▶ L0 (Hash) ──▶ L0.5 (N-gram/Jaccard) ──▶ L1 (Semantic)
               │ hit              │ hit                    │ hit
               ▼                  ▼                        ▼
         RETURN_CACHED      RETURN_CACHED            RETURN_CACHED
              ┌─────────────────┴────────────────────┐
              │              全 MISS                   │
              ▼                                        │
        KNN 难度估计 D ──▶ self_opt_decide(D) ──▶ 动作路由
```

**决策阈值链** (文档 01 §二 Step5):

| D 范围 | 动作 | 耗时预算 | 说明 |
|:------|:-----|:--------|:-----|
| `< 3.0` | `FAST_GENERATE` | 200 ms | 单次回答，本地小型模型 |
| `< 5.0` | `FAST_GENERATE_SEARCH` | 500 ms | 单次 + 搜索增强 |
| `< 6.0` | `MULTI_DIR_2` | 1500 ms | 2 方向并行 |
| `< 8.0` | `MULTI_DIR_3` | 3000 ms | 3 方向并行 |
| `≥ 8.0` | `DEEP_PATH` | 8000 ms | 全流程深度推理 |

### 2.2 缓存模式

| 条件 | 模式 | 文件 | 相似度计算 |
|:-----|:-----|:-----|:----------|
| llama.cpp **未挂载** bge-m3 | **N-gram** (默认) | `cache_ngram.h` | bigram 指纹 + Jaccard 字符频度 |
| llama.cpp **挂载** bge-m3 | Embedding | `cache_embed.h` (规划) | 512维向量余弦相似度 |

**N-gram 三级缓存详情**:

| 层级 | 机制 | 命中条件 | 实测延迟 |
|:----|:-----|:--------|:--------:|
| **L0** | Hash (djb2) 精确匹配 | hash == h && query 完全相同 && R ≥ 0.95 | **24 ns** |
| **L0.5** | Bigram 指纹 + Jaccard 模糊聚类 | max_jaccard ≥ radius (0.40) && R ≥ 0.85 | **627 ns** |
| **L1** | Jaccard 语义搜索 | sim ≥ 0.92 → HIT; sim ≥ 0.85 → HINT; else MISS | **634 ns** |

**L0.5 模糊命中验证**:

| 查询 A | 查询 B | Jaccard | vs radius=0.40 |
|:-------|:-------|:-------:|:--------------:|
| 「什么是 Rust 的所有权」 | 「解释 Rust 的所有权概念」 | **0.452** | ✅ 命中 |
| 「如何实现二分查找」 | 「二分查找的 C 语言实现」 | **0.552** | ✅ 命中 |
| Rust 查询 | 「今天天气怎么样」 | ~0.10 | ✅ 不命中 |

### 2.3 多上游模型注册 + 标签路由

```bash
./agent3_serve \
  --model mini:http://localhost:8000/v1:cpu,fast,local \
  --model deep:https://api.deepseek.com/v1:cloud,deep,paid \
  --token sk-xxx
```

**Oracle 动作 → 标签 → 模型映射**:

```
FAST_GENERATE        → tag:fast    → mini (local CPU)
FAST_GENERATE_SEARCH → tag:search  → 第一个带 search 标签的模型
MULTI_DIR_2/3        → tag:cloud   → deep (cloud API)
DEEP_PATH            → tag:deep    → deep
```

### 2.4 TimeBudget 硬时钟

| 剩余时间 | 方向数 | 场景 |
|:--------|:-----:|:-----|
| `> 8000 ms` | 4 | DEEP 全展开 |
| `> 2000 ms` | 3 | FAST 默认 (3s budget) |
| `> 500 ms`  | 2 | 收敛阶段 |
| `≤ 500 ms`  | 1 | 紧急截断保底 |

### 2.5 FSRS 自优化

```
  用户查询 → Oracle 决策 → 上游模型调用 → 微自评 rating (1~4)
      │                                                    │
      └───────────── 反馈循环 ────────────────────────────┘
      
  fsrs_update(stability)     ← rating 影响 memory decay
  self_opt_record(action, t) ← 追踪每动作成功率/延迟
  adaptive_threshold_d       ← 系统平均 D 偏移决策阈值
```

**效果**: 系统跑得越久，越了解"哪些问题简单/哪些需要深度推理"，自动微调决策边界。

---

## 3. 关键数据 (来自 benchmark)

| 指标 | 数值 |
|:-----|:-----|
| L0 命中延迟 | **24 ns** (0.024 μs) |
| L0.5 模糊命中延迟 | **627 ns** (0.63 μs) |
| L1 语义查找延迟 | **634 ns** (0.63 μs) |
| 完整 Oracle miss 延迟 | **2,240 ns** (2.24 μs) |
| L0 命中 vs 模型生成加速比 | **2,000,000×** |
| L0.5 命中 vs 模型生成加速比 | **100,000×** |
| 单元测试 | **24/24 通过** (零告警) |
| 生产编译 | **零警告** (`-Wall -Wextra -Wpedantic`) |

---

## 4. 当前状态 (2026-05-14)

| 组件 | 状态 | 说明 |
|:-----|:----:|:-----|
| `agent3_minimal.c` v2 | ✅ 完成 | N-gram 缓存 + FSRS 闭环, 24 测试通过 |
| `bench_agent3.c` | ✅ 完成 | 微基准 50K 迭代, ns 级精度 |
| `agent3_serve.c` | ✅ 可编译 | 多上游挂载 + 标签路由 + 自优化 |
| `cache_ngram.h` | ✅ 完成 | L0/L0.5/L1, 零嵌入依赖 |
| `cache_embed.h` | ⏳ 规划 | bge-m3 向量余弦后端 (开发中) |
| HTTP 服务器模式 | ⏳ 规划 | 当前 stdin 循环, 待改为 `libmicrohttpd` |
| 测试报告 + 幻灯片 | ✅ 完成 | `make test && make bench && make slides` |

---

## 5. 使用快速参考

```bash
# === 验证层 ===
cd ai/agent3/doc/python
make              # 编译原型
./agent3_minimal  # 运行演示 (6个模拟请求)
make test         # 24 项单元测试
make bench        # 微基准性能测试
make slides       # 生成 reveal.js 幻灯片
make reveal       # Python 零依赖转 HTML
python3 -m http.server 8080  # 浏览 slides.html

# === 生产层 ===
cd ai/agent3/serve
make              # 编译 (零警告)
./agent3_serve \
  --model mini:http://localhost:8000/v1:cpu,fast \
  --model deep:https://api.deepseek.com/v1:cloud,deep <<< "什么是 Rust 的所有权"
```

---

## 6. 待开发

1. **`cache_embed.h`** — bge-m3 嵌入后端 (接 llama.cpp embedding API)
2. **HTTP 服务器模式** — 监听端口, 接收 `/v1/chat/completions` 请求
3. **流式 SSE 透传** — 上游 streaming → 客户端实时展示
4. **持久化** — 缓存写盘/恢复, FSRS 状态持久化
5. **llama.cpp 直接链接** — 跳过 HTTP, 进程内调用 `llama.h`
