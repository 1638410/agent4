# Skills 目录

## 所有权说明

**Skill 归用户所有，不归 agent2 所有。**

当前目录下的 `lcrop/` 是 agent2 开发过程中使用的参考 skill。
按照设计目标，skill 应当存放在用户的 opencode 工作空间中：

```
用户的 opencode 空间/skills/
├── lcrop/SKILL.md           # 渐进式 Rust 开发质量循环
├── code-review/SKILL.md     # 代码审查方法论
├── writing/SKILL.md         # 写作风格指南
└── ...
```

agent2 通过 MCP 工具（`read_skill` / `write_skill`）访问这些 skill 文件，
将它们当作被分析的内容，用 skill_review 场景的 Phase 流水线输出优化建议。

## agent2 如何使用 skill

```
用户 opencode 空间                   agent2 系统
─────────────────                   ──────────
skills/                             search/ 层
  *.md  ──MCP read_skill──→         Phase 1b: 方向分析（完整性/一致性/可操作性/经济性）
       ←──优化建议(🔴🟡🟢)──        Phase 5: 合成优化建议
       ←──MCP write_skill──         （需用户确认门控）
```

## 当前状态

- `lcrop/SKILL.md` 是唯一的参考 skill，其内容已内嵌到 `AGENTS.md` 中
- 目标是将 lcrop 迁移到用户的 opencode 空间，此目录仅保留为 agent2 内置场景的占位
