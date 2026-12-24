# 技术交付说明 · B1 平台底座（模块 09 组织架构与权限、模块 15 基础设置）

> 分支：`b1/platform`（基于 `b0/baseline` 提交 `de63597`，不合并 `main`、不打 tag、不发布）
> 依据：[系统需求规格说明书 V1.0](requirements/系统需求规格说明书%20V1.0.md) §9、§15；[03 正式需求](requirements/03-产品资产销售提成组织权限与审批-正式需求-V1.0.md) §3；[04 正式需求](requirements/04-知识库智能体工作台报表系统设置与私有化部署-正式需求-V1.0.md) §5；[API 接口详细设计 V1.0](requirements/API接口详细设计-V1.0.md) 公共契约与模块 09/15；[数据库详细设计 V1.0](requirements/数据库详细设计-V1.0.md) 表 09.01–09.19、15.01–15.27、15.33、01.01；[专项操作权限与状态机矩阵 V1.0](requirements/专项操作权限与状态机矩阵-V1.0.md) G05/G06/G08/G18/G19/G28；[系统总体技术架构设计 V1.0](requirements/系统总体技术架构设计-V1.0.md)；[技术栈方案 V1.0](requirements/技术栈方案-V1.0.md)。
> 口径：本文件记录 B1 实际落地的接口、数据模型、迁移回退与已知边界；与正式需求冲突时以正式需求为准。旧商城、小程序、分销与原生 App 相关能力不适用。

## 1 运行单元与工程结构

Cargo workspace（Rust stable、Edition 2024，工具链见 `rust-toolchain.toml`；`Cargo.lock` 已提交）：

| 路径 | 职责 |
|---|---|
| `crates/core` | 公共契约：配置加载、时钟（固定时钟/系统时钟）、错误码、统一响应、日志与脱敏、状态机引擎、权限点目录、逐对象鉴权判定 |
| `crates/db` | PostgreSQL 连接、SQLx 迁移入口、幂等凭据、审计写入/查询、幂等重放安全视图、首位管理员初始化 |
| `crates/iam` | 模块 09 领域服务与状态机：部门、岗位、员工、任职、交接、账号、角色、绑定、授权规则、会话、客户空间、站点登记 |
| `crates/settings` | 模块 15 领域服务与状态机：主体、参数版本、字典、工作日历、企业初始化档案、Worker 到期流转 |
| `apps/api` | `hope-api`：Axum 模块化单体 HTTP 入口（统一响应/请求标识/日志脱敏/鉴权提取/幂等事务） |
| `apps/worker` | `hope-worker`：独立任务进程，周期性执行参数版本生效/失效流转（SM1505-1-A03/A04/A05） |
| `apps/migrate` | `hope-migrate`：独立迁移与初始化任务（`migrate`、`bootstrap-admin`、`check-separation`） |
| `migrations/` | SQLx 迁移脚本（只追加，不修改已发布迁移） |

不新增基础设施：无 Redis、独立消息队列、搜索引擎或第二数据库。对象存储、文件、审批、知识库等按批次在后续实施。

## 2 配置与密钥

配置仅从环境变量加载，不入库、不硬编码、不写入日志；`Config`/`MigrateConfig` 的 `Debug` 输出均以 `<redacted>` 替代连接串与探针令牌。

| 变量 | 使用方 | 说明 |
|---|---|---|
| `DATABASE_URL` | `hope-api`、`hope-worker`、测试 | 运行账号连接串；运行账号无 DDL 权限 |
| `MIGRATE_DATABASE_URL` | `hope-migrate`（`migrate`/`bootstrap-admin`/`check-separation`） | 独立迁移账号；API/Worker 不读取该变量 |
| `API_BIND` | `hope-api` | 监听地址，默认 `127.0.0.1:8080` |
| `APP_ENV` | 全部 | 环境标识，默认 `development` |
| `WORKER_INTERVAL_SECS` | `hope-worker` | 轮询间隔秒数，默认 30 |
| `SESSION_TTL_MINUTES` | `hope-api` | 会话有效分钟数，默认 480 |
| `LOGIN_LOCK_LIMIT` / `LOGIN_LOCK_MINUTES` | `hope-api` | 连续失败锁定阈值/分钟，默认 5 / 15 |
| `PROBE_TOKEN` | `hope-api` | 可选；设置后健康/就绪探针必须携带 `X-Probe-Token` |
| `LOG_LEVEL` / `LOG_FORMAT` | 全部 | 日志级别与格式（默认 JSON） |
| `BOOTSTRAP_*` | `hope-migrate bootstrap-admin` | 首位管理员初始化输入；口令只从环境读取并立即 Argon2id 哈希，不落库明文 |

**迁移账号与运行账号分离**：迁移与初始化使用 `hope_migrator`（数据库/模式属主，可执行 DDL）；应用运行使用 `hope_runtime`（仅 `SELECT/INSERT/UPDATE/DELETE` 与 `USAGE`，无 `CREATE`）。`hope-migrate check-separation` 校验两账号不同且运行账号 `has_schema_privilege(current_user,'public','CREATE') = false`，CI 在迁移后执行。

**首位管理员初始化**（部署时由获准人员执行，不在仓库保存口令）：

```bash
export MIGRATE_DATABASE_URL='postgres://hope_migrator:<迁移口令>@<host>:5432/<db>'
export BOOTSTRAP_ADMIN_LOGIN='admin'
export BOOTSTRAP_ADMIN_PASSWORD='<从密钥管理注入>'
export BOOTSTRAP_ENTITY_CODE='E001' BOOTSTRAP_ENTITY_NAME='签约主体'
export BOOTSTRAP_SITE_CODE='S001' BOOTSTRAP_SITE_NAME='官网' BOOTSTRAP_COMPANY='企业名称'
cargo run -p hope-migrate -- bootstrap-admin
```

## 3 迁移与回退

- 迁移文件（SQLx 命名顺序，只追加，不修改已发布迁移）：
  - `migrations/20261224000100_b1_platform.sql`：B1 基线表与内置角色/规则；
  - `migrations/20261224000200_b1_remediation.sql`：首轮整改（审计范围列、`mfa_verified`、`sys_file`、`wf_instance`、日历锁定、org_admin 收敛），回退脚本 `scripts/db/b1_remediation_rollback.sql`；
  - `migrations/20261224000300_b1_round3.sql`：第三轮整改（`sys_delivery_outbox` 带外投递、`wf_instance.consumed_at/consumed_by` 一次性消费、auditor 移除 `iam_member` 规则），回退脚本 `scripts/db/b1_round3_rollback.sql`（须先于 0002 回退执行）。
- 迁移内容：表 `sys_entity`、`sys_profile`、`sys_setting`、`sys_calendar`、`sys_calendar_day`、`sys_dict_item`、`cms_site`、`org_dept`、`org_position`、`org_employee`、`org_assignment`、`org_head`、`org_position_role`、`org_handover`、`org_handover_item`、`iam_account`、`iam_factor`、`iam_challenge`、`iam_session`、`iam_member`、`iam_member_site`、`iam_invite`、`iam_role`、`iam_binding`、`iam_rule`、`iam_policy_event`、`sys_request`、`sys_audit`；预置 9 个内置角色与 B1 权限规则；`sys_audit` 追加只写触发器。
- 迁移校验：CI 以迁移账号执行 `hope-migrate migrate`（重复执行幂等），随后执行 `check-separation`。
- **回退方案**：B1 为新增结构，无历史数据改写；如需回退，优先从迁移前备份恢复（或回退到 `b0/baseline` 对应空库）。若确需在保留库上回退，须负责人逐次批准后执行补偿迁移，按依赖逆序删除表（先删引用方，再删被引用方），并保留 `sys_audit` 备份与迁移记录；不得在业务请求中执行 DDL。已发布迁移不得修改，只能追加新迁移。
- 运行账号授权（部署/CI 执行，不在迁移内授予）：

```sql
CREATE ROLE hope_migrator LOGIN PASSWORD '<迁移口令>';
CREATE ROLE hope_runtime LOGIN PASSWORD '<运行口令>';
ALTER DATABASE hope OWNER TO hope_migrator;
ALTER SCHEMA public OWNER TO hope_migrator;
GRANT CONNECT ON DATABASE hope TO hope_runtime;
GRANT USAGE ON SCHEMA public TO hope_runtime;
ALTER DEFAULT PRIVILEGES FOR ROLE hope_migrator IN SCHEMA public
  GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO hope_runtime;
```

## 4 公共契约

- 统一响应：成功 `{request_id, code:"OK", message, status, data}`；失败 `{request_id, code, message, status:"failed", data:null, errors?}`；请求标识取 `X-Request-ID`（UUID，缺失自动生成并回写响应头）。
- 错误码：`400 BAD_REQUEST`、`401 UNAUTHENTICATED`、`403 FORBIDDEN`、`404 NOT_FOUND`、`409 KEY_CONFLICT`/业务冲突、`412 STALE_VERSION`、`422 INVALID_FIELD`/状态冲突、`428 VERSION_REQUIRED`、`503 UNAVAILABLE`。内部错误不向客户端泄露堆栈、SQL 或他方对象存在性。
- 写操作幂等：写接口要求 `Idempotency-Key`（≤96 字符）；同身份+动作+键同内容重放返回原对象安全视图（`sys_request` 唯一约束 `principal_key, action, request_key`），不同内容返回 `409 KEY_CONFLICT`；幂等凭据与业务写入同事务。登录等敏感认证不重放会话令牌。
- 版本控制：修改与状态流转要求 `If-Match: "<row_version>"`；缺失 `428 VERSION_REQUIRED`，过期 `412 STALE_VERSION`；事务内 `SELECT ... FOR UPDATE` 复核。
- 时间与审计：服务端时钟记录；日志与审计时间统一 ISO 8601 含偏移，接口返回 `happened_at` / `happened_at_beijing` 为北京时间 `+08:00`。固定时钟用于测试。
- 日志脱敏：结构化 JSON 日志经 `RedactingWriter` 按行脱敏；口令、令牌、摘要、Cookie、授权头、证件号、银行卡号、手机号、邮箱在键级与文本级掩码；请求中间件仅记录请求标识、方法、路径、状态与耗时，不记录请求体与敏感头。
- 金额口径：B1 未新增金额字段；后续批次金额一律使用定点或最小货币单位（`bigdecimal::BigDecimal` / `NUMERIC` / 十进制字符串），禁止浮点。
- 权限点：`crates/core/src/permissions.rs` 登记 B1 已落地接口编号与资源/动作一一映射（`API-09-xxx`、`API-15-xxx`、站点登记 `API-01-xxx`）；`auth/me` 返回当前账号已获权限点。

## 5 逐对象鉴权与隔离

判定次序：认证会话有效 → 角色/任职有效（绑定时间窗、角色启用、账号启用）→ 资源与动作匹配 → 站点/主体/客户隔离 → 数据范围 → 显式禁止优先。

- 授权单位：`iam_rule` 每条规则同时携带 `resource`、`action`、`effect(allow/deny)`、`scope_kind`、`scope_spec`、`field_modes`、有效期；判定按规则成组进行，**不把某角色的操作权与另一角色的数据范围拼接**。
- 数据范围：`self`、`self_and_collab`、`self_and_subordinates`、`all_subordinates`、`dept`、`dept_and_children`、`specified`、`all_authorized`；`scope_spec` 支持 `entity_ids/dept_ids/employee_ids/site_ids/customer_ids`。兼职不扩大主岗“本部门”范围（按主岗任职解析）。
- 隔离：会话站点与对象站点不一致拒绝；`entity_ids`/`site_ids`/`customer_ids` 限定不匹配拒绝；客户账号仅可访问所属客户企业及 `iam_member_site` 授权站点，切换企业/站点需同时满足成员与站点准入并**轮换会话**（旧令牌立即失效）；员工读取带客户归属的对象（如 `iam_member`）须显式在可访问客户清单内，否则一律拒绝（审计员不得跨客户读取客户成员）。
- 拒绝留痕：鉴权拒绝与前置条件拒绝写 `sys_audit`（`result=deny`，独立事务，不随业务回滚），不向调用方泄露他方对象信息。
- 客户账号、员工账号独立登录域；员工离职/待入职禁止登录；停用或密码重置递增 `auth_epoch` 并撤销既有会话；锁定到期自动恢复但不恢复已撤销权限。

## 6 模块 09 已落地接口与状态机

已落地接口（路径与 API 编号一致；请求/响应遵循公共契约）：

| API 编号 | 方法与路径 | 说明 |
|---|---|---|
| API-09-001/002/003/035 | `POST /api/v1/staff/departments`、`PATCH /api/v1/staff/records/org-dept/{id}`、`PATCH .../{id}/parent`、`POST .../{id}/heads` | 部门建档、基础资料维护、层级调整（防环）、负责人任期（主责不重叠、代管须截止） |
| API-09-004 | `POST /api/v1/staff/positions` | 岗位建档 |
| API-09-085 | `PUT /api/v1/staff/positions/{id}/roles` | G05 岗位默认角色配置（敏感角色标记） |
| API-09-005/006/036 | `POST /api/v1/staff/employees`、`POST .../{id}/assignments`、`PATCH /api/v1/staff/records/org-employee/{id}` | 员工建档、任职（主岗不重叠、汇报线防环）、档案维护 |
| API-09-007/011/027 | `POST .../employees/{id}/account`、`POST .../accounts/{id}/reset`、`POST .../accounts/{id}/disable` | 开通账号（待激活+限时挑战）、密码重置、停用（最后管理员保护、撤销会话、递增代次） |
| API-09-008/009/010/028 | `POST /api/v1/auth/sessions`、`POST /api/v1/auth/sessions/verify`、`POST /api/v1/auth/logout`、`GET /api/v1/auth/me` | 登录（Argon2id、失败锁定、Cookie/Bearer）、二次验证（MFA 凭据经带外投递适配器送达本人，响应不含 proof）、注销、身份与权限 |
| API-09-012 | `POST /api/v1/auth/password/complete` | 一次性凭据激活/重设密码（旧会话失效） |
| API-09-013/086 | `POST /api/v1/staff/sessions/{id}/revoke`、`GET /api/v1/staff/sessions` | G06 有效设备会话与强制退出 |
| API-09-019/037/053/054 | `POST /api/v1/staff/roles`、`PATCH /records/iam-role/{id}`、`POST /actions/iam-role/{id}/sm0916-1-a01/a02` | 角色建立、维护、停用/恢复（最后管理员保护） |
| API-09-020/021/022 | `POST .../accounts/{id}/bindings`、`POST /api/v1/staff/access-rules`、`POST /api/v1/staff/access-checks` | 角色绑定、授权规则、实际权限核验（权限矩阵验证入口） |
| API-09-023/046/047/048/049 | `POST /api/v1/staff/handovers`、`POST /actions/org-handover/{id}/...`、`POST /actions/org-handover-item/{id}/...` | 交接单与明细状态机 |
| API-09-018/087 | `POST /api/v1/portal/context`、`GET /api/v1/portal/contexts` | G08 客户空间与站点准入切换 |
| API-09-088 | `PATCH /api/v1/portal/me/profile` | G28 修改本人展示资料 |
| API-09-038/039/040/041/042/043/044/045 | `POST /api/v1/staff/actions/org-dept|org-position|org-employee/{id}/{action}` | 部门/岗位/员工状态机 |
| API-09-055/057/059/063/064/067/068/069/070/072/074/078/079/082/083/084 | `GET /api/v1/staff/records/{resource}` 与 `/{id}` | 组织、账号、角色、绑定、规则、客户成员列表与详情（逐对象过滤/鉴权） |

状态机（`crates/iam/src/state.rs`，动作编码与《专项操作权限与状态机矩阵》一致）：

| 状态机 | 表 | 已实现流转与前置条件 |
|---|---|---|
| SM0901-1 | `org_dept.state` | A01 启用→停用（子部门、在任任职未迁移则拒绝）；A02 停用→启用（上级可用且无环） |
| SM0903-1 | `org_position.active` | A01 停用（存在在岗任职则拒绝）；A02 启用 |
| SM0905-1 | `org_employee.state` | A01 待入职→在职（入职日到且有效主岗）；A02 在职→休假（需办理中交接单；移出分配池：`on_duty=false`、`accepts_lead=false`）；A03 休假→在职（有效主岗；重新验证岗位并重算接单资格）；A04/A05 →离职（立即停权、清会话、结束任职；休假走 A05） |
| SM0907-1 | `org_handover.state` | A01 草稿→办理中；A02 办理中→完成（存在未接收/异常明细则拒绝） |
| SM0908-1 | `org_handover_item.state` | A01 待接收→已接收（接收人有效）；A03 异常→待接收（重派并指定接收人） |
| SM0909-1 | `iam_account.state` | A01 激活、A02 失败锁定、A03 到期解锁、A04/A05/A06 停用（最后管理员保护）、A07 重开（待激活） |
| SM0916-1 | `iam_role.active` | A01 停用（最后管理员角色保护）；A02 恢复 |

## 7 模块 15 与站点登记已落地接口与状态机

| API 编号 | 方法与路径 | 说明 |
|---|---|---|
| API-15-001/042/043 | `POST /api/v1/staff/entities`、`POST /actions/sys-entity/{id}/sm1501-1-a01/a02` | 签约主体登记、停用（非默认主体、无启用部门、保留其他启用主体）/启用 |
| API-15-003/004/046/047 | `POST /api/v1/ops/settings/preview`、`POST /api/v1/ops/settings`、`POST /actions/sys-setting/{id}/sm1505-1-a01/a02` | 参数版本草稿预览（影响范围、当前值对比、重大事项复核标记）、提交待生效、取消 |
| API-15-034/041/050/051 | `POST /definitions/sys-dict-item`、`PATCH /records/sys-dict-item/{id}`、`POST /actions/sys-dict-item/{id}/sm1510-1-a01/a02` | 字典项建档、维护、停用/启用（同组编码唯一） |
| API-15-006/129 | `POST /api/v1/staff/calendars`、`PUT /api/v1/staff/calendars/{id}/exception` | 工作日历版本、G19 日历例外日（班次校验、版本递增） |
| API-15-128 | `PUT /api/v1/staff/company-profile` | G18 企业初始化档案（默认主体、品牌、时区、币种、`expected_version` 乐观锁） |
| API-15-068/072/073/074/077/091/098/102/103/104/107/121 | `GET /api/v1/staff/records/{sys-entity|sys-setting|sys-calendar|sys-calendar-day|sys-dict-item|sys-audit}` 与 `/{id}` | 记录列表与详情（审计仅追加；按权限过滤） |
| API-15-020/032 | `GET /api/v1/ops/health`、`GET /api/v1/ops/readiness` | 存活与就绪探测（数据库连通性；可选探针令牌） |
| API-01-010/034/036/037/038/039/040/083/107/139 | `POST /api/v1/staff/sites`、`PATCH /records/cms-site/{id}`、`PATCH /sites/{id}/branding`、`POST /actions/cms-site/{id}/{action}` | B1 站点登记、基础资料、品牌与入口配置、状态机（启用/维护/停用/回收/恢复） |

状态机（`crates/settings/src/state.rs`、`crates/iam/src/state.rs`）：

| 状态机 | 表 | 已实现流转 |
|---|---|---|
| SM1501-1 | `sys_entity.active` | A01 停用（默认主体/启用部门/唯一主体保护）；A02 启用 |
| SM1505-1 | `sys_setting.state` | A01 草稿→待生效（重大变更需复核）；A02 待生效→取消；A03 待生效→生效、A04 待生效→失效、A05 生效→失效（由 Worker 到期执行，写系统审计） |
| SM1510-1 | `sys_dict_item.active` | A01 停用；A02 启用 |
| SM0101-1 | `cms_site.status` | A01/A02/A03 →运行；A04 维护；A05/A06 停用；A07/A08 回收；A09 恢复 |

## 8 审计

- 表 `sys_audit`：操作请求标识、账号、操作者快照、动作、对象类型/编号、结果（`allow/deny/error`）、脱敏前后差异（`changes.before/after`）、理由、来源、发生时间、站点/主体/客户范围（`site_id`/`entity_id`/`customer_id`）、保全标记。
- 关键写操作（组织、账号、角色、绑定、规则、主体、参数、字典、日历、初始化档案、站点、会话注销、登录与拒绝、激活/重置、Worker 配置流转）同事务写审计；`sys_audit` 触发器禁止 `UPDATE/DELETE` 与 `TRUNCATE`，运行账号无法改写历史。
- 审计查询按站点/主体/客户闭合过滤：主体谓词不再放行无主体行（无范围历史行仅对本人可见）；`logout`、`revoke_session`、`complete_password`、登录失败等事件均写入目标账号的实体/客户范围。
- 审计差异不包含口令、令牌、挑战摘要、联系方式/证件号/开票信息明文（站点 `contacts`、主体 `legal_no/billing` 等在写入审计前脱敏）；登录成功/失败仅记录账号标识、站点、会话标识与结果。
- 一次性凭据（MFA/激活/重置）经带外投递适配器写入 `sys_delivery_outbox`（本地/CI 模拟渠道，无 API 读取入口）；不写日志、不入审计、不随接口响应返回。

## 9 测试与验证

- 单元测试（16 项：hope-core 13、hope-iam 2、hope-settings 1）：权限判定（显式禁止优先、操作与范围不跨角色拼接、部门子树、主体/站点/客户隔离）、状态机边、权限点目录唯一性、日志与 JSON 脱敏、北京时间格式、固定时钟、配置脱敏。
- 集成测试（`apps/api/tests/b1_integration.rs`，8 项，真实 PostgreSQL 18，运行账号连接，每用例独立隔离库；固定时钟 `2026-12-24T07:00:00Z`；合计 24 项）：
  - `it_15_01_health_and_readiness` 健康/就绪；
  - `it_09_01_account_lifecycle_mfa_csrf_etag` 开通/激活/重置（凭据经 outbox 带外投递，管理员响应无 proof）、MFA 仅凭口令不可完成、CSRF/ETag、锁定失效会话、设备注销、审计范围；
  - `it_09_02_permission_isolation_audit_fields` 权限矩阵与隔离、显式禁止、字段裁剪与脱敏（含 `legal_no/billing`）、审计范围与脱敏、org_admin 收敛与禁止重建越权规则、审批一次性消费/跨对象复用/版本不符、会话轮换（响应体仅 `customer_id/site_id`，令牌只经 Cookie 下发）；
  - `it_09_03_grants_approval_state_machine_concurrency` 授权复核（含受限范围与任职过期复核人被拒、正控）、可授范围、状态机与幂等动作码、SM0905 休假/返岗分配池、离职/重开、并发最后管理员；
  - `it_15_02_settings_preview_submit_worker` 参数登记/类型/预览绑定/重叠/审批一次性消费与复用拒绝、受限范围复核人被拒、证据归属与状态、Worker 到期与切换、字典；
  - `it_15_03_calendar_profile` 日历班次/锁定/复制、初始化档案、默认主体停用保护；
  - `it_09_04_me_profile_g28` 客户本人展示资料（G28）；
  - `it_15_04_migration_separation_audit_rollback` 迁移/运行账号分离、审计只追加（含 TRUNCATE）、0003/0002 回退脚本演练与重新迁移。
- 本地/CI 命令：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo build --workspace --all-targets
cargo test --workspace
python3 scripts/ci/check_docs.py
(cd docs/requirements && sha256sum -c SHA256SUMS.txt)
```

集成测试需设置 `ADMIN_DATABASE_URL`（建库账号，每用例创建隔离库）、`MIGRATE_DATABASE_URL`（迁移账号）与 `DATABASE_URL`（运行账号）；任一项缺失测试直接失败，不得静默跳过（CI 必设）。测试使用合成数据与固定时钟。

## 10 已知边界与后续批次

- B1 未实现：全部 88/135 接口中的其余接口（客户注册/邀请/审核全流程、OIDC/短信网关等外部认证渠道、员工批量导入、模块开关与收款账户版本、扩展字段、打印模板、导入导出、连接与存储、任务中心与备份恢复等）；将在 B2–B6 按批准批次补充。
- 多因素（API-09-008/009）已实现：`mfa_required` 账号登录仅返回 `challenge_id`，一次性凭据经 `DeliveryAdapter` 带外投递送达本人；本地/CI 使用 `OutboxDelivery` 写入 `sys_delivery_outbox` 以便核验，生产替换为短信/邮件/OTP 适配器（`AppState::with_delivery`）。挑战完成前不建立可用会话。
- 审批消费侧（B1-R03/R12）：B1 不提供模块 10 的审批创建/决定接口（属 B4）；`validate_approval`/`validate_setting_approval` 校验审批单绑定 `object_id`、`action`、`source_version` 且一次性消费（`consumed_at/consumed_by`）。复核人须为启用员工域账号、员工在职/休假、绑定及关联任职在有效期内（复用 `load_rules_in`），且其有效规则的数据范围（主体/站点/客户/部门）覆盖审批目标对象（`reviewer_can_review`）。B1 集成测试以 SQL 造数模拟已通过审批单，已在测试中以 `fixture_approval` 明确标注为夹具，不代表审批模块已验收。
- `cms_site` 的 `contacts`、`sys_entity` 的 `legal_no/billing` 等敏感字段：响应默认掩码（仅显式 full 字段策略返回明文），审计写入前脱敏，日志同样脱敏。
- 客户企业表 `crm_customer` 属模块 02（B2）；B1 的 `iam_member.customer_id` 暂为无物理外键的 UUID，B2 建表后以追加迁移补外键。
- `cms_site` 的 `logo_id/dark_logo_id/icon_id/published_id` 暂未建物理外键（对应 `sys_file`/`cms_release` 属 B2/B6）；站点装修、域名、发布在 B2。
- 字段级加密与脱敏展示（成本、底价等业务字段）待 B2/B4 结合业务字段落地；B1 已保证日志/审计/响应视图不含凭据与联系方式/证件号/开票信息明文（站点 `contacts`、主体 `legal_no/billing` 纳入字段策略与审计脱敏）。
- 幂等重放返回结果对象当前安全视图（`sys_request` 未新增响应快照列，保持数据库设计 V1.0 字段）；若对象在重放前被再次修改，重放视图以当前状态为准。
- 状态流转响应的 `history_id`：授权类变更取 `iam_policy_event.id`，其余取同事务审计事件 `sys_audit.id`。
- 选择客户空间（API-09-018，B1-R11）：响应体仅返回 `customer_id`/`site_id`，轮换后的新会话令牌只经 `HttpOnly; Secure` Cookie 下发，不进入响应体或日志。
- 本次未部署、未接生产库、未新增基础设施；CI 仅使用临时 PostgreSQL 18 服务容器执行迁移校验与测试。

### 10.1 已知边界与待办（B1-R13~R16、outbox 投递边界）

> 以下为第三轮复验确认的非阻断边界，已登记待后续批次或部署前处理；不影响 B1 已关闭项结论。

| 编号 | 边界/限制 | 处理批次或要求 |
|---|---|---|
| B1-R13 | 员工 `Principal.allowed_customer_ids` 当前未填充，导致任何员工（含显式授予客户范围规则者）对 `iam_member` 等客户归属对象一律被拒；属过度收紧的功能限制（安全方向保守，不构成越权） | B2/B4 客户成员管理时按有效规则/客户授权填充员工可访问客户清单，并补显式客户范围规则的正向测试 |
| B1-R14 | 未知账号登录失败（`account_id=NULL`）与客户事件（`entity_id=NULL`、`account_id=客户`）不满足审计谓词 `account_id=$9`，对审计员不可见；属可见性不足，不构成越权泄露 | B2/B4 审计查询按身份域补充可见性规则（如站点/主体或客户域审计员范围），并补审计 API 可见性测试 |
| B1-R15 | `switch_context` 在会话已绑定站点时只能沿用原站点，跨站切换依赖重新登录，未实现 G08“跨站通过一次性码兑换”；切换响应无 `row_version`/ETag，幂等重放因旧令牌已撤销不可达（客户端丢响应需重新登录） | B2 站点/门户能力落地时实现跨站一次性码兑换与会话上下文幂等语义 |
| B1-R16 | `redact_json` 敏感键表未包含 `legal_no/billing`；当前实体创建/流转审计未写这两字段，故未实际泄露，但后续若在审计/日志写入实体 `legal_no/billing` 存在回归风险 | B2 起在 `crates/core/src/redact.rs` 键表补齐 `legal_no/billing/tax_no` 等并补脱敏单测；新增实体审计字段前必须完成 |
| 投递边界 | `sys_delivery_outbox` 以明文保存一次性凭据（`proof`）供本地/CI 核验；默认 `OutboxDelivery` 仅落库不实际发送短信/邮件/OTP | **部署前必须替换为真实带外投递适配器**（`AppState::with_delivery`），禁止生产使用默认 outbox 适配器；同时制定 outbox 表访问控制、保留期与清理策略（或改用不落明文的渠道适配器） |
