---
name: lcrop
description: 渐进式 Rust 开发质量循环 — 模块化、一致性检验、逻辑修正、测试、重构、注释、文档，Git 贯穿全流程，随时代码 review
---

# 推理节奏

## 一条原则

**从最浅处开始。走一步。检查。够了就停。**

## 一个循环

```
直接答？→ 搜 → 发散 → 解剖
         ↓    ↓     ↓     ↓
        每步后自检：能答了吗？值吗？继续吗？
```

## 三个自问

1. **能答了吗** — 有足够信息给出有置信度的回答？
2. **值吗** — 这一步花的 token 换来了有用的东西？
3. **继续吗** — 还需要下一步，还是已经过思考了？

## 两条铁律

- 不确定就说 🟠/🔴。外部信息标注来源+日期。
- 扩搜最多两次。两次不行就诚实说"当前信息不足"。

---

# Rust 开发质量循环

## §1 模块化 (L1 — 结构层)

触发条件：新增文件、拆分功能、跨 crate 设计等。

- **可见性最小化**：pub 仅暴露必要接口，内部类型/函数默认私有
- **Crate 分层**：`-core`（纯数据+逻辑）← `-impl`（具体实现）← `bin`（入口）。禁止循环依赖
- **Trait 边界**：对外暴露 trait 而非具体类型。mock 友好
- **mod 组织**：一个概念一个 mod；禁止巨型文件 (>500行)
- **Git 对应**：
  - 每个独立模块/文件 = 一个独立 feature 分支：`feat/<模块名>`
  - 模块边界即 commit 边界：一个模块的引入应能用一句 Conventional Commit 说清
  - 新建 crate 前先开 issue/PR 说明拆分动机与接口草案

## §2 一致性检验 (L1 — 语法/范式层)

触发条件：新增 API、修改公开接口。

- **命名一致性**：`as_*` vs `to_*` vs `into_*` 统一；`new` 不 fallible
- **错误类型**：同 crate 内统一 Error enum，禁止 String 做错误
- **unsafe 审计**：每处 unsafe 有 SAFETY 注释，说明不变量
- **Git 对应**：
  - pre-commit hook：`cargo fmt --check && cargo clippy -- -D warnings`
  - pre-push hook：`cargo test` 全量，阻断未经一致性和测试的推送
  - CI 最小流水线：fmt → clippy → test → doc。任一失败阻断 merge

## §3 逻辑检查修正 (L2 — 语义层)

触发条件：性能问题、并发 bug、borrow 困境、逻辑错误。

- **所有权流图**：标注生命周期，无 use-after-free / double-borrow
- **并发正确性**：Arc<Mutex<>> vs channel 选型理由；Send+Sync 传播
- **错误处理**：unwrap 仅用于不可恢复。业务逻辑用 Result 传播
- **边界条件**：空集合、零值、溢出、panic-unwind safety
- **Git 对应**：
  - bug 修复分支：`fix/<issue-id>-<简述>`，关联 issue
  - 排查时用 `git bisect` 定位回归 commit，修复后追加 regression test
  - 每次逻辑修正 = 一次隔离提交，便于 revert 和 review

## §4 单元测试 (L1 — 验证层)

触发条件：新增/修改任何 impl 块或公开函数。

- **单元测试**：`#[cfg(test)]`，覆盖 happy-path + 边界 + error-path
- **集成测试**：`tests/` 目录，模拟真实调用链
- **文档测试**：代码示例即为 test，`cargo test` 一并执行
- **属性测试**：proptest 覆盖输入空间（数值/集合必用）
- **Git 对应**：
  - 测试与代码同 commit，功能和测试不拆开提
  - 每个 commit 之后的可工作状态由全量测试保证
  - CI 中 `cargo tarpaulin` 输出覆盖率报告，覆盖率下降触发 review 警告

## §5 重构 (L2 — 优化层)

触发条件：重复代码 > 3 处、函数体 > 50 行、结构体字段 > 8。

- **提取原则**：DRY，不过度抽象。内联 → 模块内提取 → trait 抽象
- **类型驱动**：newtype 替换裸类型；enum 替换 bool 参数
- **性能重构**：Iterator 惰性 → Cow 减少分配 → 必要时 rayon
- **不变量收敛**：散落 assert → 类型级保证 (NonZero, BoundedInt)
- **Git 对应**：
  - 重构与功能变更严格分 commit。commit 以 `refactor:` 开头
  - commit body 解释"原来怎样 → 改成什么 → 为什么"
  - 重构 PR 只含行为等价变更。CI 全绿方可 merge
  - 禁止「顺手重构」

## §6 代码注释 (L1 — 可读层)

触发条件：任何新增代码。

- **公开 API**：`///` 含总结 + `# Errors` + `# Panics` + `# Examples`
- **实现注释**：`//` 解释"为什么"而非"什么"
- **模块注释**：`//!` 在 mod 首行说明模块职责与设计意图
- **禁止项**：不写 `// TODO: 优化` —— TODO 必须含 issue 链接
- **Git 对应**：
  - commit message 遵循 **Conventional Commits**：`feat:` / `fix:` / `refactor:` / `docs:` / `test:` / `chore:`
  - commit 标题 ≤ 72 字符，英文祈使句
  - 推送前 `git log --oneline origin/main..HEAD` 自审
  - 禁止提交含 `dbg!` / `println!` 遗留调试代码

## §7 写文档 (L2 — 交付层)

触发条件：功能完成、API 稳定、准备发布。

- **模块级 rustdoc**：首页有用途 + 快速上手示例
- **Crate 级文档**：lib.rs 顶部有功能列表 + 最小可用示例
- **示例程序**：`examples/` 下脚本，`cargo run --example` 可运行
- **变更日志**：CHANGELOG.md 遵循 Keep a Changelog
- **Git 对应**：
  - 发版用 `git tag -a v0.x.y`，附 Release Notes
  - 推荐 `git-cliff` 从 Conventional Commits 自动生成 CHANGELOG
  - main 只允许 squash/rebase-merge，禁止直接 push
  - 发版后 commit 必须带 tag

## §R 代码 Review（横切能力 — 随时可触发）

触发方式：用户说 "review 一下" / "帮我看看这段" / "CR" / 任何阶段完成后主动问。

### Review 框架 (L0-L2 渐进)

**L0 — 快速扫描**（30 秒完成）：
- 编译通过吗？`cargo check`
- clippy 有红牌吗？
- 一眼能见的：unwrap/expect、硬编码密钥、TODO 无链接

**L1 — 结构化 Review**（触及所有模块时做）：
- 公开 API 签名是否合理？泛型约束是否最小化？
- 错误类型是否统一？Result 传播是否完整？
- unsafe 是否有 SAFETY 注释？
- 并发路径是否有 data race 隐患？
- 模块职责是否单一？有循环依赖吗？

**L2 — 深度 Review**（关键路径/发版前做）：
- 所有权与生命周期是否最小化 borrow 范围？
- 性能热点：不必要的 clone / alloc / 大锁临界区？
- 测试覆盖率：边界条件全覆盖了吗？miri 通过了吗？
- API 设计：是否符合 Rust 惯用法？向后兼容吗？

### Review 输出格式

每个发现标注等级，给出位置和建议：

```
🔴 阻断 — <简述> — <文件:行号>
🟡 建议 — <简述> — <文件:行号>
🟢 赞 — <简述> — <文件:行号>
```

### Review 与 Git 联动

- Review 通过 = 批准 merge。未通过则列清单，修改后可追加 `fixup!` commit，通过后 squash
- 大 PR 建议拆分为若干独立 review 的 commit 链，逐个过
- Review 意见可由 `git notes` 暂存，PR 中展开为 comment

---

## 阶段选择表

| 触发意图 | 启动层 | 必做 | CR 触发点 | Git 要点 |
|---------|--------|------|----------|---------|
| 新写代码 | §1→§4→§6 | 模块化+测试+注释 | §4 后 L1 review | feat 分支 / 同 commit / pre-commit |
| 修bug | §3→§4 | 逻辑修正+测试 | §4 后 L1 review | fix 分支 / bisect / 隔离提交 |
| CR 请求 | §R | L0→L1→L2 按需 | 全流程 | 自审 log / 原子性 / review 后 squash |
| 发版前 | §2→§4→§7 | 一致性+测试+文档 | §7 前 L2 review | tag / CHANGELOG / main 保护 |
| 性能优化 | §3→§5→§4 | 逻辑+重构+bench | §5 后 L1 review | 独立 refactor commit / CI benchmark |
| 随口问 | §R L0 | 快速扫描 | 即时 | — |
