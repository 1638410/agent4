# 内置模板

agent4 内置 4 个生产级 Flow 模板，一键创建即可使用。

---

## Q&A — 通用问答

最简单的单轮问答流程：输入 → LLM → 输出。

```mermaid
graph LR
    input_1[用户输入] --> llm_1[LLM 回答] --> output_1[返回结果]
```

**创建：**

```bash
curl -X POST http://localhost:8080/api/flows/from-template/qa
```

**适用场景：** 日常问答、知识查询、闲聊

**配置要点：**
- `temperature: 0.7` — 适中的创造性
- `max_tokens: 1024` — 足够覆盖大多数回答

---

## Code Review — 代码审查

专业的代码审查流程：输入代码 → LLM 以审查角色分析 → 输出报告。

```mermaid
graph LR
    input_1[粘贴代码] --> llm_1[审查分析] --> output_1[审查报告]
```

**创建：**

```bash
curl -X POST http://localhost:8080/api/flows/from-template/code-review
```

**系统提示词要点：**

1. :material-shield-alert: 安全性问题
2. :material-lightning-bolt: 性能瓶颈
3. :material-book-open: 代码可读性
4. :material-check-all: 最佳实践偏离

每个问题标注严重程度：:red_circle: 高 / :yellow_circle: 中 / :green_circle: 低

**适用场景：** 代码审查、PR review、代码质量检查

**配置要点：**
- `temperature: 0.3` — 低温度保证一致性
- `max_tokens: 2048` — 留足审查报告空间

---

## Search Enhanced — 搜索增强

先查缓存，未命中时调用模型并将结果写入缓存。

```mermaid
graph LR
    input_1[用户提问] --> cache_1[缓存检查]
    cache_1 -- 命中 --> output_1[返回结果]
    cache_1 -- 未命中 --> llm_1[LLM 回答]
    llm_1 --> output_1
```

**创建：**

```bash
curl -X POST http://localhost:8080/api/flows/from-template/search-enhanced
```

**适用场景：** 高频重复查询、API 服务、知识库问答

**配置要点：**
- `cache_ttl: 300` — 5 分钟缓存有效期
- `temperature: 0.5` — 平衡一致性和多样性

---

## Translate — 中英互译

自动检测语言方向并翻译。

```mermaid
graph LR
    input_1[输入原文] --> llm_1[翻译引擎] --> output_1[译文]
```

**创建：**

```bash
curl -X POST http://localhost:8080/api/flows/from-template/translate
```

**系统提示词规则：**
- 中文输入 → 翻译成 English
- English input → 翻译成 中文
- 保持原意，不添加解释
- 只输出译文

**适用场景：** 文档翻译、聊天翻译、内容本地化

**配置要点：**
- `temperature: 0.2` — 低温度保证翻译准确性
- `max_tokens: 2048` — 支持长文本

---

## 模板管理

### 列出所有模板

```bash
curl http://localhost:8080/api/flows/templates
```

### 从模板创建

```bash
# 模板名对应：qa / code-review / search-enhanced / translate
curl -X POST http://localhost:8080/api/flows/from-template/{name}
```

创建的 Flow 会复制模板的全部节点和边，可以自由修改。

!!! tip "修改模板"
    创建的 Flow 与模板独立，修改 Flow 不会影响模板，反之亦然。
