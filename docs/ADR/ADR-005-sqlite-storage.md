# ADR-005：SQLite 存储、迁移与并发策略

- 状态：已定版（2026-12-25，Q-04：接受当前 schema 与 busy_timeout=2000ms；rusqlite 0.44.0 bundled）
- 日期：2026-12-17
- 关联需求：RT-11-01/02/03/05/09/10/11/12/13/21/22、PROJECT_STRUCTURE §7

## 背景

本地 SQLite 存主机、分组、连接 profile、设置、受控任务记录、迁移版本与最小本地日志；凭据只存引用；关键变更用事务且 commit 成功才显示已保存；busy 等待有界；并发冲突检测；迁移失败保留原数据；备份/导出排除秘密。

## 备选方案

1. **rusqlite 0.44.0 + bundled feature（候选）**
   - 证据：MIT，MSRV 1.89，crate 185 KB；bundled 内嵌 SQLite 便于 Windows（见 DEPENDENCY_REVIEW §3.6）。
   - 优点：轻量、成熟、事务与 busy timeout API 完备。
2. 其他 ORM：增加体积与抽象层，当前无必要。

## 决定（候选）

候选决定：rusqlite + `bundled`。Repository 只暴露领域操作，不向 UI 暴露任意 SQL。事务与 `busy_timeout` 上限由存储层集中管理。**具体 schema 字段、迁移版本号与并发冲突检测字段（版本号/时间戳）待定**，见 OPEN_QUESTIONS。

## 影响

- 提交成功前不得向前端返回"已保存"（RT-11-05）；失败返回 SafeError，不自动重放。
- 迁移按版本顺序、使用事务；失败保留原数据库并阻止不安全写入（RT-11-13/21/22）。
- 备份/导出白名单排除凭据引用以外的秘密字段（RT-11-12）；凭据引用本身可保留但不导出秘密内容。
- 终端输出、查询内容、完整用户路径不入库（ARCHITECTURE §11.1）。

## 迁移办法

schema 变更须新增迁移步骤与测试，保留旧库升级路径；旧版本打开新库阻止写入并警告（RT-11-22）。

### 版本锁定与实现情况（2026-12-18）

- rusqlite 0.44.0 (bundled) 已锁定于 Cargo.lock；serde 1.0.230 (derive)/serde_json 1.0.157 已引入为直接依赖（备份 JSON 白名单 schema），均标注已批准（2026-12-22）。
- `storage/repositories/host_repository.rs` 已实现：事务 CRUD、`updated_at` 乐观锁冲突检测（RT-11-10/RT-05-09）、commit 成功才算保存（RT-11-05）。
- `storage/backup.rs` 已实现：导出白名单 JSON（不含秘密，RT-11-12）、恢复单事务失败回滚保留原数据（RT-11-13）；应用层接线（命令/UI）未实现。
- 冲突检测机制已定为 `updated_at` 单调版本（unix 秒），代替原待定的"版本号/时间戳二选一"；仍属候选。
## 待确认

- schema 表/字段、迁移版本号、busy_timeout 具体毫秒、冲突检测机制。
- 是否引入迁移工具依赖（当前候选自行实现版本化步骤）。
- 版本锁定情况（2026-12-17）：rusqlite 0.44.0（bundled，libsqlite3-sys 0.41.0）已锁定于 Cargo.lock 并标注 pending approval（russh 候选未引入）。候选 schema 与 busy_timeout=2000ms 已在 `src-tauri/src/storage/` 实现，具体值仍待确认。
