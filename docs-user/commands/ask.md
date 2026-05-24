# ask — 命令行问答

单次问答，无需启动服务。FSRS Oracle 先检查缓存，未命中则调用模型。

---

## 用法

```bash
agent4 ask [OPTIONS] <QUERY>
```

## 选项

| 选项 | 简写 | 说明 |
|:-----|:----:|:-----|
| `--verbose` | `-v` | 显示 FSRS Oracle 决策链 |
| `--deep` | `-d` | 使用 DEEP 模式（最多 4 方向，30s 时限） |

---

## 示例

### 基础问答

```bash
agent4 ask "Rust 的所有权规则是什么？"
```

### 查看决策链

```bash
agent4 ask "解释蒙特卡洛树搜索" --verbose
```

输出：

```
[MODE] FAST (3s)
[STAGE-0] FastGenerate — scenario=qa difficulty=3.2 cold_start=true
[FSRS] Oracle decided: FastGenerate (D=3.2)
[MODEL] calling local-llama …
[MODEL] response received (847 chars)
[回答内容...]
```

### 深度推理

```bash
agent4 ask "分析这段代码的性能瓶颈：fn process..." --deep --verbose
```

输出：

```
[MODE] DEEP (30s)
[STAGE-0] MultiDirection(3) — scenario=code_review difficulty=6.5 cold_start=false
[FSRS] Oracle decided: MultiDirection (D=6.5, 3 dirs)
[MODEL] calling local-llama …
[MCTS] explored 12 nodes, 3 rollouts
[回答内容...]
```

### 缓存命中

当相同问题被再次询问时，自动命中缓存：

```bash
agent4 ask "Rust 的所有权规则是什么？" --verbose
```

输出：

```
[MODE] FAST (3s)
[CACHE] Some(C0) HIT — returned
[之前的回答内容...]
```

!!! success "零推理返回"
    缓存命中时不会调用模型，延迟 < 1ms。

---

## 决策链解读

`--verbose` 输出的字段含义：

| 字段 | 含义 |
|:-----|:-----|
| `MODE` | 当前模式：FAST (3s) 或 DEEP (30s) |
| `stage.action` | Oracle 决策动作：`ReturnCached` / `FastGenerate` / `MultiDirection(N)` / `DeepPath` |
| `stage.scenario` | 场景分类：`qa` / `code_review` / `translate` / `search` 等 |
| `stage.estimated_difficulty` | FSRS 预估难度（0-10），由 KNN + AutoThink 计算 |
| `stage.is_cold_start` | 是否冷启动（无历史数据） |
| `stage.cached_response` | 缓存命中时显示缓存内容 |
| `stage.cache_hit` | 命中层级：`C0` / `C0_5` / `C1` |

---

## 与 serve 的区别

| 维度 | `ask` | `serve` |
|:-----|:-----:|:-------:|
| 运行模式 | 单次，执行完退出 | 持续运行，监听 HTTP |
| 缓存写回 | ✅ 写入 | ✅ 写入 |
| MCTS 可视化 | ❌ | ✅ WebSocket |
| Flow 执行 | ❌ | ✅ 完整 DAG |
| 适用场景 | 快速验证、脚本集成 | 生产服务、Web UI |
