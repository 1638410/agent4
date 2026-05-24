# Python MVP：当前实现参考

> `python/agent3_minimal.py` + `python/eval_mmlu_pro.py`
> 当前 ~700 行 Python，实现了原质量优先架构的核心子集。
> 新架构的 Rust 实现需保持与此 Python MVP 的兼容。

---

## 一、文件结构

```
python/
├── agent3_minimal.c     ← ✨ C 极简实现 (Speed-First 新架构, ~550 行)
├── agent3_minimal.py    ← 核心算法 (~480 行, 原质量优先架构)
├── eval_mmlu_pro.py     ← MMLU-Pro 跑分脚本 (~226 行)
├── Makefile             ← ✨ C 编译: `make` 或 `make run`
├── README.md            ← 当前文件
├── pyproject.toml       ← 依赖: openai, pandas
└── .venv/               ← uv 虚拟环境
```

## 二、当前实现的功能

### agent3_minimal.py

| 功能 | 状态 | 说明 |
|------|:----:|------|
| Phase 1a 直接回答 | ✅ | `phase_1a(query)` |
| Phase 1b 4 方向并行 | ✅ | `phase_1b(query)` + asyncio.wait(FIRST_COMPLETED) |
| Phase 1c 交叉讨论 | ✅ | `phase_1c(results, query)` |
| Phase 5 合成 | ✅ | `phase_5(revised, query)` |
| 评分共识 | ✅ | `Rating` dataclass + `_ratings_close()` |
| 思考预算 | ✅ | `THINKING_BUDGET=256` (默认) |
| 流式输出 | ✅ | `chat(stream=True)` |
| 思考模型检测 | ✅ | `is_reasoning_model()` |
| 答案字母提取 | ✅ | `extract_answer_letter()` |
| verbose 模式 | ✅ | 逐阶段打印评分和输出 |

### eval_mmlu_pro.py

| 功能 | 说明 |
|------|------|
| MMLU-Pro 加载 | 从 HF Mirror 下载 parquet (4MB) |
| 自动评分 | JSON 优先 + regex fallback 提取答案字母 |
| 分类统计 | 14 个学科单独统计准确率 |
| 结果保存 | `eval_mmlu_pro_results.json` |

## 三、环境变量参考

| 变量 | 默认值 | 说明 |
|------|:-----:|------|
| `AGENT3_MODEL` | `qwen-math-plus` | 模型名 |
| `AGENT3_BASE_URL` | DashScope | API 端点 |
| `OPENAI_API_KEY` | — | API Key |
| `AGENT3_THINKING_BUDGET` | `256` | 思考链 token 上限 |
| `AGENT3_RATING_CONSENSUS` | `1` | 评分共识开关 |
| `AGENT3_CONSENSUS_EPSILON` | `0.15` | 共识阈值 |
| `AGENT3_FORCE_FULL` | `0` | 强制全流程 (测试用) |

## 四、与新架构的映射

```
速度优先架构                  Python MVP
─────────────────────────────────────────────
Layer 0 判定层                ❌ 未实现
FSRS Oracle                   ❌ 未实现 (关键词评分代替)
Layer 1 预热层                ❌ 未实现
Phase 1a                     ✅ phase_1a()
Phase 1b-FAST                 ❌ 只有 Phase 1b (4方向)
Phase 1c                     ✅ phase_1c()
FAST/DEEP 分拆                ❌ 只有 DEEP 路径
Layer 3 后处理                ❌ 未实现 (直接返回)
缓存层                        ❌ 无状态
意图归一化                    ❌ 未实现
AutoThink 规则引擎            ❌ 未实现
TimeBudget 控制器             ❌ 未实现
GPU/CPU 流水线                ❌ N/A (云端 API)
```

## 五、迁移计划

```
Phase S0: 在 Python MVP 旁并行实现
          Rust: cache/ + core/fsrs_oracle.rs
          Python: 不变

Phase S1: Python MVP 作为 FASt 路径 fallback
          Rust: scenario/phase_1a.rs + phase_1b.rs
          Python: 简化成 DirectStrategy (单次回答)

Phase S2: 缓存层就绪后
          Python: 可选接入 Rust 缓存 (通过 FFI)
          
Phase S3-4: DEEP 路径稳定后
          Python: 作为 DEEP 路径的 testing harness
```

## 六、C 极简实现（Speed-First 新架构）

> `python/agent3_minimal.c` — 基于 doc/ 全部 12 个文档（含勘误修正）的纯 C 实现。
> 无外部依赖，仅需 C11 编译器 + libm。

### 实现的功能

| 模块 | 说明 | 对应文档 |
|------|------|:--------:|
| FSRS 状态机 | R_cache 计算 + update() | 01 §三 |
| L0 Hash 缓存 | DJB2 精确匹配, R>0.95 | 04 §一 |
| L0.5 意图归一化 | 指纹提取 + 聚类, R>0.85 | 04 §六 |
| L1 语义缓存 | Jaccard 模拟 cosine, 双阈值 | 04 §一 |
| KNN 难度预判 | K=5 距离加权, 冷启动分支 | 01 §四 |
| FSRS Oracle | Step1-5 零推理预判 | 01 §二 |
| TimeBudget | FAST 3s / DEEP 30s 硬截止 | 05 §一~四 |
| FAST 路径 | Oracle → Phase1a → [Phase1b] → Phase5 | 02 §一~五 |
| DEEP 路径 | 4 方向 + 合成 (示意) | 03 §一~七 |
| 超时截断 | 剩余时间不足时降级 | 05 §四 |

### 勘误修正对照

| 勘误编号 | 问题 | 代码中处理 |
|:--------:|------|-----------|
| E002 命名冲突 | 缓存/记忆/漏斗 L1/L2/L3 混淆 | 代码内用 `l0_`, `l0_5_`, `l1_` 前缀 + 注释标明所属体系 |
| E004 延迟矛盾 | 200t@25tok/s ≠ 200ms | 模拟 `simulated_*` 函数不挂接 tok/s 数字，延迟数字由入参控制 |
| E010 双重控制 | 方向数决策冲突 | 代码: `min(FSRS.oracle_dirs, TimeBudget.cap)` |
| E013 冷启动 | KNN 空时返回 D=5.0 过于乐观 | 冷启动标志触发 ACTION_FAST_GENERATE |

### 编译运行

```bash
cd python
make          # 编译
make run      # 编译 + 运行
# 或直接:
gcc -std=c11 -Wall -Wextra -O2 -o agent3_minimal agent3_minimal.c -lm
./agent3_minimal
```

预期输出：6 条请求 → 缓存命中统计 → R_cache 衰减 → 超时截断 → DEEP 演示

---

## 七、运行命令

```bash
# Python MVP (质量优先)
cd python
export AGENT3_MODEL=qwen3.5-35b-a3b
uv run python3 agent3_minimal.py "问题"
uv run python3 eval_mmlu_pro.py --samples 20

# 新架构 (速度优先) — 规划中
cd ..
cargo run -- -m "问题"                    # FAST 默认
cargo run -- --deep -m "问题"              # DEEP 模式
cargo run -- --benchmark --samples 20      # MMLU-Pro 跑分
```
