# 应用配置

`config/app.json` 是 agent4 的唯一配置文件。`agent4 init` 会自动生成带默认值的初始文件。

---

## 完整结构

```json
{
  "server": { … },
  "models": [ … ],
  "cache": { … },
  "fsrs": { … },
  "mcts": { … }
}
```

---

## server — 服务配置

```json
{
  "server": {
    "host": "0.0.0.0",
    "port": 8080,
    "static_dir": "static"
  }
}
```

| 字段 | 类型 | 默认值 | 说明 |
|:-----|:----:|:------:|:-----|
| `host` | string | `"0.0.0.0"` | 监听地址 |
| `port` | u16 | `8080` | 监听端口 |
| `static_dir` | path | `"static"` | 前端静态文件目录 |

CLI 参数 `--port` 和 `--host` 会覆盖此处的配置。

---

## cache — 缓存配置

```json
{
  "cache": {
    "ngram_n": 3,
    "l0_ttl_secs": 300,
    "l1_ttl_secs": 3600,
    "max_l0_entries": 1024,
    "max_l1_entries": 8192
  }
}
```

| 字段 | 类型 | 默认值 | 说明 |
|:-----|:----:|:------:|:-----|
| `ngram_n` | usize | `3` | Ngram 哈希的 n 值 |
| `l0_ttl_secs` | u64 | `300` | L0 精确匹配缓存 TTL（秒） |
| `l1_ttl_secs` | u64 | `3600` | L1 语义匹配缓存 TTL（秒） |
| `max_l0_entries` | usize | `1024` | L0 最大条目数 |
| `max_l1_entries` | usize | `8192` | L1 最大条目数 |

!!! tip "调优建议"
    - 高吞吐场景：增大 `max_l0_entries` 和 `max_l1_entries`
    - 内容变化频繁：减小 `l0_ttl_secs`
    - ngram_n=3 对中文和英文均适用

---

## fsrs — FSRS 遗忘曲线

```json
{
  "fsrs": {
    "default_difficulty": 5.0,
    "default_stability_days": 1.0,
    "w": [0.4, 0.6, 2.4, 5.8, 4.93, 0.94, 0.86, 0.01, 1.49, 0.14, 0.94, 2.18, 0.05, 0.34, 1.26, 0.29, 2.61, 0.17, 0.0]
  }
}
```

| 字段 | 类型 | 默认值 | 说明 |
|:-----|:----:|:------:|:-----|
| `default_difficulty` | f32 | `5.0` | 新节点的默认难度（0-10） |
| `default_stability_days` | f32 | `1.0` | 新节点的默认稳定性（天） |
| `w` | [f32; 19] | FSRS-5 参数 | 遗忘曲线权重（19 维向量） |

!!! warning "w 参数不要随意修改"
    `w` 是 FSRS-5 算法的 19 个拟合参数，除非你知道自己在做什么，否则保持默认值。

---

## mcts — MCTS 搜索

```json
{
  "mcts": {
    "exploration_constant": 1.41,
    "max_rollouts": 50,
    "max_depth": 10
  }
}
```

| 字段 | 类型 | 默认值 | 说明 |
|:-----|:----:|:------:|:-----|
| `exploration_constant` | f32 | `1.41` | UCB1 探索常数（√2） |
| `max_rollouts` | usize | `50` | 每次搜索最大模拟次数 |
| `max_depth` | usize | `10` | 搜索树最大深度 |
