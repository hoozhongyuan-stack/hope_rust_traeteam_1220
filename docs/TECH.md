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
  - `migrations/20261224000300_b1_round3.sql`：第三轮整改（`sys_delivery_outbox` 带外投递、`wf_instance.consumed_at/consumed_by` 一次性消费、auditor 移除 `iam_member` 规则），回退脚本 `scripts/db/b1_round3_rollback.sql`（须先于 0002 回退执行）；
  - `migrations/20261224000400_b2_cms_crm.sql`：B2 获客与销售（24 张 `cms_*`（除既有 `cms_site`，补域名 `cms_domain`）、31 张 `crm_*`、`desk_todo`；补 `cms_site` logo/dark_logo/icon/published 外键与 `iam_member.customer_id` 外键；B2 角色规则与销售专属禁止规则），回退脚本 `scripts/db/b2_cms_crm_rollback.sql`；
  - `migrations/20261224000500_b2_supplement.sql`：B2 补充（P0-3 最小 `pr_product`/`pr_edition`、受控文件 `sys_upload`/`sys_file_blob` 与产品外键；P0-2/P0-4 所需最小权限规则），回退脚本 `scripts/db/b2_supplement_rollback.sql`（B2 回退顺序：0005 → 0004 → B1 0003/0002）。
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
  - `it_09_01_account_lifecycle_mfa_csrf_etag` 开通/激活/重置（凭据经 outbox 带外投递，管理员响应无 proof）、MFA 仅凭口令不可完成、CSRF/ETag、锁定失效会话、设备注销、审计范围；B1-FE-02：`GET /auth/csrf`（API-09-032）与 `auth/me.csrf`（API-09-028）同源一致、`expires_at` 带 `+08:00`、`Cache-Control: no-store`、匿名/无效会话 401 `09_032_SESSION`、错误 CSRF 写 403 `CSRF_FAILED`、取回的 CSRF 可完成 Cookie 写操作；
  - `it_09_02_permission_isolation_audit_fields` 权限矩阵与隔离、显式禁止、字段裁剪与脱敏（含 `legal_no/billing`）、审计范围与脱敏、org_admin 收敛与禁止重建越权规则、审批一次性消费/跨对象复用/版本不符、会话轮换（响应体仅 `customer_id/site_id`，令牌只经 Cookie 下发）；B1-FE-02：空间切换响应头 `X-CSRF-Token` 等于新 Cookie 对应 CSRF、与旧值不同、`Cache-Control: no-store`，旧 CSRF 配新 Cookie 写 403 `CSRF_FAILED`，新 CSRF 写 200；
  - `it_09_03_grants_approval_state_machine_concurrency` 授权复核（含受限范围与任职过期复核人被拒、正控）、可授范围、状态机与幂等动作码、SM0905 休假/返岗分配池、离职/重开、并发最后管理员；B1-FE-01：最后管理员停用被拒（409 `09_027_LAST_ADMIN`）与后续登录均在 5 秒超时内返回（防持行锁写拒绝审计自锁）；B1-FE-06：`GET /staff/records/org-position-role` 回读已配置岗位默认角色且敏感角色标记正确、`auth/me.permissions` 含 `API-09-058`；
  - `it_15_02_settings_preview_submit_worker` 参数登记/类型/预览绑定/重叠/审批一次性消费与复用拒绝、受限范围复核人被拒、证据归属与状态、Worker 到期与切换、字典；
  - `it_15_03_calendar_profile` 日历班次/锁定/复制、初始化档案、默认主体停用保护；B1-FE-04：例外日写入 200 后 `GET /staff/records/sys-calendar-day` 列表含该例外日、详情 200；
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
- 幂等重放返回首响应 DTO 快照（0007 追加 `sys_request.response_snapshot`，与业务写入同事务；与首响应同形，详见 §14.1）；认证令牌类响应不落快照。
- 状态流转响应的 `history_id`：授权类变更取 `iam_policy_event.id`，其余取同事务审计事件 `sys_audit.id`。
- 选择客户空间（API-09-018，B1-R11）：响应体仅返回 `customer_id`/`site_id`，轮换后的新会话令牌只经 `HttpOnly; Secure` Cookie 下发，不进入响应体或日志；轮换后的新会话防伪值经响应头 `X-CSRF-Token` 返回并附 `Cache-Control: no-store`（B1-FE-02，见 §10.3）。
- 会话防伪值（B1-FE-02）：`GET /api/v1/auth/csrf`（API-09-032）返回 `data.csrf` 与 `data.expires_at`（北京时间 ISO 8601 含偏移），`Cache-Control: no-store`，无效/缺失会话统一 401 `09_032_SESSION`；`GET /api/v1/auth/me`（API-09-028）的 `data.csrf` 与之一致。CSRF 计算仍为 `SHA256(会话令牌 + ":csrf")`，令牌仅存于 HttpOnly Cookie。API 文档所述“`auth/csrf` 还允许访客会话”中访客会话不在 B1 范围，故匿名请求当前返回 401，待后续批次访客会话落地后再开放。
- 本次未部署、未接生产库、未新增基础设施；CI 仅使用临时 PostgreSQL 18 服务容器执行迁移校验与测试。

### 10.1 已知边界与待办（B1-R13~R16、outbox 投递边界、B1-ACC-03 测试缺口）

> 以下为第三轮复验与 05 本轮复验（[docs/QUALITY.md](QUALITY.md) §12.3）确认的非阻断边界，已登记待后续批次或部署前处理；不影响 B1 已关闭项结论。

| 编号 | 边界/限制 | 处理批次或要求 |
|---|---|---|
| B1-R13 | 员工 `Principal.allowed_customer_ids` 当前未填充，导致任何员工（含显式授予客户范围规则者）对 `iam_member` 等客户归属对象一律被拒；属过度收紧的功能限制（安全方向保守，不构成越权） | B2/B4 客户成员管理时按有效规则/客户授权填充员工可访问客户清单，并补显式客户范围规则的正向测试 |
| B1-R14 | 未知账号登录失败（`account_id=NULL`）与客户事件（`entity_id=NULL`、`account_id=客户`）不满足审计谓词 `account_id=$9`，对审计员不可见；属可见性不足，不构成越权泄露 | B2/B4 审计查询按身份域补充可见性规则（如站点/主体或客户域审计员范围），并补审计 API 可见性测试 |
| B1-R15 | `switch_context` 在会话已绑定站点时只能沿用原站点，跨站切换依赖重新登录，未实现 G08“跨站通过一次性码兑换”；切换响应无 `row_version`/ETag，幂等重放因旧令牌已撤销不可达（客户端丢响应需重新登录） | B2 站点/门户能力落地时实现跨站一次性码兑换与会话上下文幂等语义 |
| B1-R16 | `redact_json` 敏感键表未包含 `legal_no/billing`；当前实体创建/流转审计未写这两字段，故未实际泄露，但后续若在审计/日志写入实体 `legal_no/billing` 存在回归风险 | B2 起在 `crates/core/src/redact.rs` 键表补齐 `legal_no/billing/tax_no` 等并补脱敏单测；新增实体审计字段前必须完成 |
| 投递边界 | `sys_delivery_outbox` 以明文保存一次性凭据（`proof`）供本地/CI 核验；默认 `OutboxDelivery` 仅落库不实际发送短信/邮件/OTP | **部署前必须替换为真实带外投递适配器**（`AppState::with_delivery`），禁止生产使用默认 outbox 适配器；同时制定 outbox 表访问控制、保留期与清理策略（或改用不落明文的渠道适配器） |
| B1-ACC-03 | 测试缺口（05 复验 §12.3 登记，非阻断）：新增 `sys_calendar_day`/`org_position_role` 两个记录资源未单列越权 403 负向集成用例（代码鉴权路径正确）；e2e 未单列受限账号直接输入受限 URL 的 403 项；`e2e-results.json` 的 `simulatedHttpResponses: 0` 为脚本常量而非自动计数（脚本无 HTTP mock） | 后续批次补测试，本轮不改代码：在 `apps/api/tests/b1_integration.rs` 补两资源普通员工/受限范围越权 403 负向用例；在 `run-e2e.mjs` 补受限账号直访受限路由 403 项，并将 `simulatedHttpResponses` 改为自动计数 |

### 10.2 前端联调发现的契约缺口、后端缺陷与文档差异（含 04 适配后当前状态）

> 来源：04 在隔离本地环境以真实 `hope-api` + PostgreSQL 18.7 + Chromium（Vite 同源代理 `/api`，`hope_session` 为 `HttpOnly; Secure; SameSite=Lax`）联调并核对路由/模型源码发现。按负责人当时要求，**未修改后端与契约**，按影响在界面做保守兜底并呈报助理/负责人。`B1-R13`–`B1-R16` 与 outbox 投递边界沿用 §10.1 原结论，不重复展开。**后续处置（负责人批准方案 A，仅修 B1-FE-01/02/04/06）见 §10.3。**04 前端适配与真实浏览器复测已完成（最后一列“当前状态”）：B1-FE-01/02/04/06 已关闭（05 独立验收通过（复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12）），B1-FE-03 退出清 Cookie 与 B1-FE-05 主体隔离按要求继续保持登记未关闭。****

| 编号 | 类别/级别 | 出处 | 事实与实测证据 | 影响与前端处理（不编造规则） | 建议处理  当前状态（04 适配复测） |
|---|---|---|---|---|---|---|
| B1-FE-01 | 后端缺陷·高（实测死锁） | `apps/api/src/handlers/mod.rs` `svc_try!` 与 `record_rejection`；`crates/iam/src/org.rs` `disable_account`（约 2000–2055 行） | 【修复前发现记录】`svc_try!` 在业务写事务 `tx` 尚未回滚/释放时先 `await record_rejection(...)`（独立连接写 `sys_audit`）。`disable_account` 已对目标 `iam_account` 行执行 `SELECT ... FOR UPDATE`；随后 `record_rejection` 插入 `sys_audit`（`account_id` 外键引用 `iam_account.id`）需申请同一行 `FOR KEY SHARE` 锁，与未释放的 `FOR UPDATE` 冲突。实测 `pg_stat_activity`/`pg_locks`：pid 17556 `idle in transaction`（最后查询 `SELECT COUNT(DISTINCT b.account_id) ... FROM iam_binding`），pid 15608 `INSERT INTO sys_audit` `blockers={17556}`，后续 pid 16367/16364 `UPDATE iam_account`（登录清失败次数）连锁阻塞 `{17556}`/`{16367}`；终止 4 个本地死锁会话后 API 立即恢复。原始取证文件保存在交付证据目录 `deadlock-pg_stat_activity.txt` / `deadlock-pg_locks.txt`。 | 当前前端直接调用真实 `POST /staff/accounts/{id}/disable`，无任何模拟拦截：收到 409 `09_027_LAST_ADMIN` 时 `ReasonDialog` 驻留并显示“最后管理员保护”，保留非敏感原因输入；本轮真实浏览器实测在 392ms 内返回 409，随后 `/auth/me` 立即返回 200、拒绝审计落库（对比原死锁取证已归档历史）。 | 03 修复：`svc_try!` 在调用 `record_rejection` 前显式 `tx.rollback().await`（或将错误返回调用方，在 `tx` 释放后再写拒绝审计），排查所有持锁后走 `svc_try!` 的 409/412/422 路径；05 补带超时断言的最后管理员停用测试。  已关闭（后端 `4f996ef` 修复 + 04 实测通过，待 05 独立验收） |
| B1-FE-02 | 接口缺失/文档冲突·高 | UI-09-05、API-09-032 与 UI-09-05 展示字段 `data.csrf` / `data.csrf`（`auth/me`）；后端 `routes.rs`、`auth/me` `me_view` | 【修复前发现记录】正式文档定义 `GET /api/v1/auth/csrf` 返回 `data.csrf` 且 `auth/me` 返回 `csrf`；后端未注册 `/api/v1/auth/csrf`（实测 404 空响应体），`me_view` 也不返回 `csrf`/`csrf_token`。CSRF 值为 `SHA256(会话令牌 + ":csrf")`，会话令牌在 HttpOnly Cookie 中前端不可读。同时 `POST /portal/context` 按 B1-R11 只返回 `customer_id/site_id` 并轮换 Cookie。 | 当前前端已适配全部新来源：① `fetchMe`（登录后、刷新守卫恢复、空间切换后）从 `auth/me.csrf` 写入内存 CSRF；② 写请求内存 CSRF 为空时先调 `GET /auth/csrf` 自动恢复；③ 收到服务端 `CSRF_FAILED` 时以 `force=true` 强制重取并沿用同一幂等键自动重试一次（CSRF 由中间件在业务前拦截，重试安全）；④ `switchCustomerSpace` 优先读取响应头 `X-CSRF-Token`，再由随后 `auth/me.csrf` 同源复核并提示“新防伪令牌已恢复”。CSRF 仍只存内存、不落 localStorage/sessionStorage；仅当自动恢复及重试仍失败（如会话失效 401）才弹原地口令/MFA 重验证对话框。 | 03/02 决定按 API-09-032 实现受控 `GET /auth/csrf` 或在 `auth/me` 增加当前会话 `csrf` 字段（并处理空间切换后的获取路径）。  已关闭（后端 `4f996ef` 补齐 + 04 适配实测通过，待 05 独立验收） |
| B1-FE-03 | 契约差异·中（B2 已修复） | `handlers/auth.rs` `logout` / `with_cookie` | `POST /auth/logout` 服务端撤销会话并写审计成功，但不发送 `Set-Cookie` 清除 `hope_session`。实测退出后旧 Cookie 值仍在浏览器，携带该 Cookie 请求 `/auth/me` 返回 401（服务端已失效）。 | 前端退出清理全部内存状态与上下文；若因缺少 CSRF 导致服务端注销未确认，跳转登录页并显示显式警告「服务端会话注销未确认」，不静默宣称已注销。 | 后端 `logout` 成功响应补 `Set-Cookie: hope_session=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0`。  **B2 已修复（分支 `b2/backend`）**：`logout` 成功与幂等重放响应均经 `clear_cookie` 清除同 Path/HttpOnly/Secure/SameSite Cookie（`Max-Age=0`）；集成测试断言响应头、旧令牌 401 注销撤销；待 05 验收 |
| B1-FE-04 | 后端资源映射不一致·高 | `apps/api/src/handlers/records.rs` `map_resource` 与 `crates/core/src/permissions.rs`（API-15-074）、迁移 0001/0002 角色规则 | 【修复前发现记录】`API-15-074` 在目录与 `auth/me` 中为 `resource=sys_calendar, action=list_day`，`org_admin` 规则授 `sys_calendar` `*`；但 `map_resource("sys-calendar-day")` 返回 `("sys_calendar_day", "list_day", "read_day")`，`list_records` 按 `resource=sys_calendar_day` 检查权限。实测 `PUT /staff/calendars/{id}/exception` 返回 **200** 写入成功，而 `GET /staff/records/sys-calendar-day` 对 `org_admin` 返回 **403 无列表访问权限**。 | 当前前端已去除“例外日列表读取受限（B1-FE-GAP）”专用兜底告警，仅保留通用 `ErrorBanner` 处理真实加载错误。例外写入后同步刷新日历版本与例外日列表，月历格与例外明细均按服务端返回渲染（实测 2026-12-26 显示“调休上班”且明细表出现该行）。 | 03 统一 `sys-calendar-day` 列表鉴权的资源与动作映射（或将规则与目录对齐到 `sys_calendar_day`），补真实列表正向集成断言。  已关闭（后端 `4f996ef` 修复 + 04 适配实测通过，待 05 独立验收） |
| B1-FE-05 | 隔离规则冲突·高（B2 已修复） | `crates/core/src/authz.rs` `isolation_ok`（Staff 分支 253–258 行）、`crates/iam/src/service.rs` `load_target`（`sys_entity` / `sys_profile`） | Staff 隔离规则强制 `principal.entity_id == target.entity_id`（在规则判定前执行，授权规则不能放宽）；`load_target("sys_entity")` 把 `entity_id` 设为主体自身的 `id`，`sys_profile` 设为 `default_entity_id`。实测以主岗部门属 E001 的 `org_admin` 调用 `POST /staff/entities` 创建新主体返回 200 后，`GET /records/sys-entity` 仍只返回 `E001`，对新主体执行停用动作返回 **403**。若企业档案 `default_entity_id` 改为其他主体，`sys_profile` 同样可能对当前管理员不可见。 | 多签约主体登记后的跨主体管理与默认主体切换无法在当前主体绑定会话中闭环。前端主体下拉仅使用后端可见的启用主体列表，并显示主体隔离说明，暂停「切换到另一主体作为默认主体后继续在原会话编排」的自动操作。 | 02/03 明确多签约主体档案的隔离键语义（主体不是租户也不是单一隔离实例；按 SRS 15.1 一个实例可维护多主体），调整 `sys_entity`/`sys_profile` 的目标范围判定或在授权规则中建模可管理主体集合。  **B2 已按 03 建议修复（分支 `b2/backend`）**：`isolation_ok` Staff 分支对 `sys_entity`/`sys_profile` 不再按主岗主体硬隔离；`load_target` 两资源目标主体键置 `None`，统一由 `org_admin` 类规则与主体范围控制；新增「新建其他主体可见/可停用/默认主体切换」集成测试；按 P0-5 新主体初态停用、复核后启用；待 05 验收 |
| B1-FE-06 | 接口/资源未开放·中 | UI-09-02、API-09-058 `/api/v1/staff/records/org-position-role`；`records.rs map_resource` | 【修复前发现记录】`org-position-role` 未加入 `map_resource`，权限目录亦无 `API-09-058`（权限表 `org_position_role` 已存在且 `update_position_roles` 写入）。实测 `GET /api/v1/staff/records/org-position-role` 返回 **404**。 | 当前前端已彻底去除 404 未开放提示与本地回执缓存兜底：直接读取 `GET /staff/records/org-position-role`（`API-09-058`，`org_position`/`config_roles`）结果作为“变更前”并初始化已选角色；保存后重新拉取该服务端列表刷新持久状态。前端 `permissions.ts` 同步补入 `API-09-058`。实测重开 G05 抽屉正确回显已保存“销售”角色且无差异时禁存。 | 03 在 `map_resource` 开放 `org-position-role` 并补权限目录/规则与回读测试，或在正式文档调整回读契约。  已关闭（后端 `4f996ef` 开放 + 04 适配实测通过，待 05 独立验收） |
| B1-FE-07 | 接口未纳入 B1·中（已属批次边界） | UI-09-06 API-09-029/030 `/auth/challenges(/confirm)`；UI-09-05 `auth/me` 字段表 `actions/profile_etag/avatar_id` | 后端仅实现 `POST /auth/password/complete`（`challenge_id`+`proof`+`new_password`），无按联系方式在线申请/确认验证码接口；`auth/me` 返回 `permissions` 数组，不返回 `actions`/`profile_etag`/`avatar_id`/`login`/`entity_id`。另实测员工档案 `pending` 时即便账号已激活登录也返回 403 `员工当前状态不可登录`（合理跨对象约束）。 | UI-09-06 采用「输入带外收到的 challenge_id/proof → 设置新密码 → 完成」三步卡，明确告知不做在线发送验证码，客户端仅做 UUID 与密码策略预检；因 `me` 无登录名，原地重验证弹窗需用户输入登录名。员工激活提示引导确认已办理入职。 | 后续批次实现或修订正式文档字段表；考虑在 `auth/me` 补 `login`（非敏感）便于界面回显。  仍登记（非阻断批次边界，前端已适配） |
| B1-FE-08 | 查询与分页差异·中 | API 文档通用列表 Query `state/active/dept_id/employee_id/cursor/limit` 与 `page.next_cursor/has_more` | `records.rs RecordQuery` 仅含 `account_id/object_type/object_id/action/result/limit`（无 `deny_unknown_fields`，多余参数被忽略），`list_records` 对组织/设置/站点资源不按 Query 过滤、不用 `limit`，直接返回全部可见 `{items}`，不返回 `page`。 | 前端拉取授权可见集后在客户端做关键字/状态/部门筛选、树构建与默认 20 条/页分页；筛选条件改变重置页码到第 1 页。当前数据量小可用；大组织数据量上来后需后端补服务端过滤与游标分页。 | 后续按 API 文档补通用 `RecordQuery` 过滤白名单与 `ok_page` 分页。  仍登记（非阻断差异，前端本地筛选分页适配） |
| B1-FE-09 | 字段与路径细节差异·中 | 多处 | ① UI-15-04 写 `/api/v1/ops/records/sys-setting`，后端在 `/api/v1/staff/records/sys-setting`；② `ReparentDept`（`deny_unknown_fields`）只收 `{parent_id}`，文档写必填 `reason`（前端只传 `parent_id`）；③ `CompanyProfile` 只校验 body `expected_version`（新建 0/更新 `row_version`），不读 `If-Match`；`create_assignment`/`set_head` 服务层不校验 `If-Match`（前端所有写统一携带 `If-Match` 与 `Idempotency-Key`）；④ `field_modes.modes` 后端仅允许 `full/masked/hidden`（非「可见/编辑/导出」），`access-check` 返回 `fields:{fields,modes}`；⑤ `contexts` 员工项 `host` 实际为站点 `code`，客户项 `company` 取站点 `s.company` 而非客户企业名（`crm_customer` 属 B2）。 | 前端全部按后端真实 DTO/路径提交（避免 400），客户空间卡额外展示 `customer_id` 区分同站点下不同企业空间。 | 02/03 同步正式文档或在后端按文档补齐（以负责人裁决为准）。  仍登记（非阻断细节差异，前端已按后端契约适配） |
| B1-FE-10 | 状态机/动作差异·中 | UI-09-16、UI-15-04、UI-09-03 与 `org.rs`/`settings` 状态机 | ① `transition_handover` 的 `SM0907-1-A01` 只改状态，不按原归属自动生成明细（明细由 `POST /staff/handovers` `items` 创建）；② `API-09-024 POST /staff/handover-items/{id}/assign` 无路由；③ 明细状态码为 `pending/accepted/failed`（UI 写「异常」）；④ `SM1505-1-A02` 只支持 `scheduled→canceled`，草稿（`draft`）无作废接口；⑤ 任职只有新增接口，B1 无结束原主岗任职接口。 | 前端只在明细级提供合法边（未指定接收人禁接收并提示 `09_048_GUARD`；`failed` 显示「异常」并支持 A03 重派 `{receiver_id, reason}`）；参数页只对 `scheduled` 显示取消并对草稿给原因说明；员工登记任职在已有未结束主岗时预检提示改登兼职（避免主岗冲突）。 | 03/02 明确交接明细生成责任、草稿处置与任职结束/调岗接口归属批次。  仍登记（非阻断状态机/动作差异，前端已按适用边适配） |
| B1-FE-11 | 权限目录覆盖差异·低/中 | `crates/core/src/permissions.rs` `B1_PERMISSIONS` 与 `me_view`、`iam_rule` | `me.permissions` 只枚举目录内点，缺 `org-handover` 列表/详情与 `org-handover-item` 列表（UI 页列 `API-09-061/062/076/077`）以及 `cms_site` 的 `sm0101-1-a02/a03/a06/a08`（目录合并为 `API-01-036/038/039`），但后端 `authorize_existing` 按具体 `act` 鉴权且 `org_admin` 规则为资源 `*`。`site_operator` 目录含 `API-01-036` 但规则只授 `a01/a04/a05/a07/a09`。另外整改后 `org_admin` 规则不含 `sys_audit` 与 `iam_member`，因此 `org_admin` 通过 API 授予含 `sys_audit` 的 `auditor` 角色会被 `09_020_GRANT_EXCESS` 正确拒绝（不可转授超出自身权限）。 | 前端对目录内权限严格隐藏按钮；对目录未登记但后端存在的读动作交由服务端鉴权并优雅处理 403/404，避免因目录缺项误隐藏 `org_admin` 可用功能。权限测试预置审计员/管理员绑定使用明确标注的 SQL 夹具，未绕过非转授规则。 | 03 将已落地接口的权限目录与角色规则一次性对齐，避免目录并集表达多动作时产生误授权或误隐藏。  仍登记（非阻断目录差异，前端按目录内外规则适配） |


> 本地工程环境说明（非契约问题、未改仓库工具链配置）：本沙箱本地 `node` 为 `v22.23.4`（前端依赖要求 `>=22.12`，同时满足 CI Node 24）；本地 rustup 默认源对 `rust-toolchain.toml` 精确版本 `1.100.1` 同步 404，但已安装 `stable` 即 `rustc 1.100.1`，本地 Rust 验证使用 `RUSTUP_TOOLCHAIN=stable` 执行（GitHub CI 本身设置 `RUSTUP_TOOLCHAIN: stable`，不受影响）；本地无系统 `/usr/bin/cc`，本地 Rust 构建使用临时 `/tmp` 下的 sysroot2 `gcc-14` 包装脚本，未写入仓库。

### 10.3 B1 前端联调暴露项处置（负责人批准方案 A，2026-12-24）

> 范围约束：本轮仅修复后端 B1-FE-01/02/04/06；B1-FE-03、B1-FE-05 及 B1-R13–R16、outbox 投递边界只登记不改。修复提交 `4f996ef662d178e32e51d503844b2a1c36da3155`（分支 `b1/platform`）；04 已完成前端适配与回归（已改用 `auth/me.csrf`、`GET /auth/csrf` 与切换响应头 `X-CSRF-Token`；去除日历例外与岗位角色兜底；最后管理员停用改为真实后端 409 验证），实测证据见 §11.4。05 独立复验已通过（复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12，验收人 05，验收日期 2026-12-24）。

| 编号 | 状态 | 修复位置 | 说明 |
|---|---|---|---|
| B1-FE-01 | 已修复并经 04 真实复测（05 独立验收通过：复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12） | `apps/api/src/handlers/mod.rs` `svc_try!`（约 229–253 行）；调用点 `apps/api/src/handlers/iam.rs`（28 处）、`settings.rs`（12 处）、`sites.rs`（4 处） | 宏签名增加 `$tx`；Err 分支先 `$tx.rollback().await` 释放业务事务（含 `iam_account` 等行锁），再由独立连接写拒绝审计 `record_rejection`（仍为独立事务，不随业务回滚）。覆盖全部 409/412/422/428 拒绝路径。 |
| B1-FE-02 | 已修复并完成 04 前端适配与实测（05 独立验收通过：复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12） | `apps/api/src/routes.rs`（`/api/v1/auth/csrf`）；`apps/api/src/handlers/auth.rs` `csrf`（227–263 行）与 `me`（265–282 行）；`apps/api/src/handlers/iam.rs` `switch_context`（1515–1526 行） | `GET /auth/csrf` 返回 `data.csrf`/`data.expires_at`、`Cache-Control: no-store`、无效会话 401 `09_032_SESSION`；`auth/me` 增加 `data.csrf`；`switch_context` 响应体仍仅 `customer_id`/`site_id`（保持 B1-R11），新 CSRF 经响应头 `X-CSRF-Token` 返回并加 `no-store`。访客会话未在 B1 实现，匿名请求返回 401，待后续批次开放。 |
| B1-FE-04 | 已修复并完成 04 前端适配与实测（05 独立验收通过：复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12） | `crates/iam/src/service.rs` `authz_resource_for`（675–682 行）、`list_records`（684–731 行）、`get_record`（733–766 行）；`apps/api/src/handlers/records.rs` `map_resource`（43 行） | 表资源 `sys_calendar_day` 的规则匹配与逐对象鉴权映射到权限目录资源 `sys_calendar`（`list_day`/`read_day`，API-15-074/104），`table_for_resource`/`load_target` 仍按 `sys_calendar_day` 取数与取范围。 |
| B1-FE-06 | 已修复并完成 04 前端适配与实测（05 独立验收通过：复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12） | `apps/api/src/handlers/records.rs` `map_resource`（29–30 行）；`crates/core/src/permissions.rs`（API-09-058，约 270–277 行）；`crates/iam/src/service.rs` `load_target`（515–533 行）、`table_for_resource`（668 行）、`authz_resource_for`（679 行） | 开放 `GET /staff/records/org-position-role`（及详情），鉴权资源归 `org_position`/`config_roles`（API-09-058/085）；`load_target` 由 `dept_id` 推导部门子树与主体范围；权限目录补 `API-09-058`。 |

新增/加强测试（`apps/api/tests/b1_integration.rs`，合计仍为 8 集成 + 16 单元 = 24 项）：

- `it_09_03_grants_approval_state_machine_concurrency`：B1-FE-01 最后管理员停用被拒 409 `09_027_LAST_ADMIN` 与后续登录均在 5 秒 `tokio::time::timeout` 内返回（约 3436–3490 行）；B1-FE-06 `org-position-role` 列表回读与 `auth/me.permissions` 含 `API-09-058`（约 2990–3025 行）。
- `it_09_01_account_lifecycle_mfa_csrf_etag`：B1-FE-02 `GET /auth/csrf`、`auth/me.csrf` 一致性、`expires_at` 偏移、`no-store`、匿名/无效会话 401、错误 CSRF 403 `CSRF_FAILED`、正确 CSRF 写 200（约 1232–1302 行）。
- `it_09_02_permission_isolation_audit_fields`：B1-FE-02 空间切换响应头 `X-CSRF-Token` 与轮换后 Cookie 一致、不同于旧 CSRF、`no-store`；旧 CSRF + 新 Cookie 写 403，新 CSRF 写 200（约 2120–2163 行）。
- `it_15_03_calendar_profile`：B1-FE-04 例外日写入 200 后 `GET /staff/records/sys-calendar-day` 列表含该例外日、详情 200（约 4368–4395 行）。

范围外登记（本轮未改代码；`B1-R13`–`B1-R16` 与 outbox 投递边界保持 §10.1 原结论不变）：

| 编号 | 登记与后续 |
|---|---|
| B1-FE-03 | `logout` 成功响应仍未补清除 Cookie（`Set-Cookie: hope_session=; ... Max-Age=0`）；服务端已撤销会话，旧 Cookie 访问 `/auth/me` 返回 401。待负责人/02 决定后随后续批次补，或由前端维持现有「注销未确认」提示与内存清理。 |
| B1-FE-05 | 待 02 与 03 给结论（本轮不改代码）。**03 裁决建议**：主体既非租户也非单一隔离实例（SRS 15.1 一个实例可维护多签约主体），`sys_entity`/`sys_profile` 不宜继续以「`principal.entity_id == 目标自身 id`」作为员工隔离键。建议在正式需求/数据库设计中明确「可管理主体集合」语义，并按其一实现：①（推荐）将 `sys_entity`/`sys_profile` 定为组织管理类资源，目标隔离键不取主体自身 id（如取 `entity_id=None` 或主体所属管理范围），改由 `org_admin` 的 `sys_entity:*`/`sys_profile:save` 授权规则与数据范围（如新增主体范围规则字段或允许主体管理集合）控制；② 若维持「一会话一主体」硬隔离，则在需求中明确多主体登记仅可由平台/跨主体管理身份办理，并补齐对应身份与授权模型。无论哪种，均需 02 修订页面交互（UI-15-01 主体下拉与默认主体切换）与 03 补集成测试（新建其他主体后可见、可停用/启用、默认主体切换）。 |

## 11 B1 前端交付说明（PC 后台 `apps/admin-web`）

- **工作区与目录**：仓库新增根 [package.json](../package.json)、[pnpm-workspace.yaml](../pnpm-workspace.yaml) 与 [pnpm-lock.yaml](../pnpm-lock.yaml)，PC 后台应用位于 [apps/admin-web](../apps/admin-web/)（包名 `@hope/admin-web`）。栈：Vue 3 + Vite 6 + TypeScript（strict）+ Element Plus 2 + Pinia + Vue Router 4；Vitest 3 + `@vitest/coverage-v8` 单元/组件测试。不引入 ECharts（本轮无获批图表页），不引入外部字体或 CDN 请求。
- **工具链与 CI**：`packageManager: pnpm@10.12.4`。[ci.yml](../.github/workflows/ci.yml) 原有 `node` 任务因根 `package.json`/`pnpm-workspace.yaml` 出现而自动启用，pnpm 固定为 `10.12.4`、Node `24`；执行 `pnpm install --frozen-lockfile` 与 `pnpm -r --if-present typecheck/test/build`。`apps/admin-web` 的 `test` 脚本即 `vitest run --coverage`，CI 强制执行核心模块覆盖率门槛（行/语句/函数/分支 ≥80%）。Rust 任务配置未改。
- **命令（仓库根目录）**：

  ```bash
  pnpm install --frozen-lockfile
  pnpm -r typecheck
  pnpm -r test
  pnpm -r build
  # 本地联调（后端默认 8080，可用 VITE_API_PROXY_TARGET 覆盖；生产由 NGINX 同源反代 /api）
  pnpm --filter @hope/admin-web dev
  ```

- **同源与 Cookie 约定**：后端 Cookie 为 `HttpOnly; Secure; SameSite=Lax; Path=/` 且后端未启用 CORS，故前端只发相对路径 `/api/...`（`fetch` `credentials: 'same-origin'`、`cache: 'no-store'`、绝不携带 `Authorization: Bearer`）。开发环境由 Vite `server.proxy['/api']` 转发到 `VITE_API_PROXY_TARGET`（默认 `http://127.0.0.1:8080`，`changeOrigin: false` 保持 Host）；生产须由统一入口 NGINX 将前端静态资源与 `/api` 同源路由（`localhost` 下 Chromium 认可 Secure Cookie，非 localhost 的纯 HTTP 主机浏览器会拒收 Secure Cookie，部署须 HTTPS）。

### 11.1 会话、CSRF、幂等与版本控制实现

- **会话与空间清理**：`hope_session` 只由服务端 Cookie 管理。Pinia `stores/session.ts` 仅在内存保存 `csrfToken`、当前 `me`、会话到期时间与可选空间列表，不使用 `localStorage`/`sessionStorage`/JS Cookie 持久化令牌。路由守卫首次进入受保护页通过 `GET /auth/me` 用 Cookie 恢复身份。`contextEpoch` 在身份变更/空间切换时递增并作为路由视图 `key`，强制清空旧视图、筛选、选择与未关闭状态，满足“切换后清除旧数据”。401 回调清理会话回登录页（只接受以 `/` 开头的站内 `return_path`，防开放重定向）；写请求内存 CSRF 为空时先经 `GET /auth/csrf` 自动恢复，收到 `CSRF_FAILED` 时强制重取并沿用同一幂等键自动重试一次；仅自动恢复或重试仍失败时才打开原地口令/MFA 重验证对话框（保留当前页表单状态）。
- **写请求头**：所有 `POST/PUT/PATCH/DELETE` 统一发送 `Idempotency-Key`（`b1-<32 hex>`，35 字符 ≤96）与 `If-Match: "<version>"`；后端强制 `If-Match` 的接口由调用方传入精确 `row_version`（特别注意：`开通账号` 用员工 `row_version`；`授予角色/重置/停用` 用账号 `row_version`；`强制退出设备` 用会话 `row_version`；`例外日` 用**日历版本** `row_version` 且保存后刷新日历版本；`岗位默认角色` 用岗位 `row_version`；`企业档案` 同时传 body `expected_version`）。幂等键存储器按「作用域 + 载荷稳定序列化指纹」复用：网络失败重试载荷不变沿用原键，修改载荷自动换新键，成功后清理该作用域键。
- **CSRF（已按 `4f996ef` 完成三来源适配）**：除 `/auth/sessions`、`/auth/sessions/verify`、`/auth/password/complete` 豁免路径外，写请求必须携带内存 `X-CSRF-Token`。来源优先级与恢复链：① `fetchMe` 收到 `auth/me` 的 `data.csrf` 即刷新内存令牌（浏览器整页刷新后无需重新口令即可写）；② 写请求发起时内存为空则调 `GET /auth/csrf`（`data.csrf`）补齐；③ 若服务端返回 `CSRF_FAILED`，强制调 `GET /auth/csrf`（绕过内存缓存）并沿用原 `Idempotency-Key` 自动重试一次，仍失败才回调打开重验证；④ 空间切换 `POST /portal/context` 优先读响应头 `X-CSRF-Token`，并立即由 `fetchMe` 的 `data.csrf` 同源复核。匿名调 `GET /auth/csrf` 按后端约定返回 401 `09_032_SESSION`（B1 未实现访客会话）。

### 11.2 字段掩码、权限裁剪、状态机与反馈

- **字段掩码**：后端敏感字段（`phone`/`email`/`contacts`/`legal_no`/`billing` 等）在无 `full` 字段策略时默认返回掩码文本，`hidden` 时移除键。组件 `MaskedText.vue` 以锁标识与提示展示掩码/隐藏，不回填到输入框；员工电话/邮箱、站点 `contacts.phone` 采用「新值输入留空不改」并只在用户显式输入新值时提交，站点 `contacts` 因后端整组替换而增加「掩码原值未输入新号时阻止静默丢号」校验。参数 `finance.bank_account`/`restore.source` 在预览外的前端列表展示再次掩码 `credential_ref`，不在输入框回填。
- **权限裁剪**：`lib/permissions.ts` 内嵌与后端 `B1_PERMISSIONS` 一致的目录。目录内权限（菜单、按钮）按 `auth/me` `permissions` 严格判定（审计员只读菜单可见、新建/修改/启停按钮隐藏；无权限直接访问路由跳 `/403` 且零业务列表请求泄漏）。目录未登记但后端支持的动作交由服务端逐对象鉴权并处理 403。最后管理员保护提供页面常驻提示与 `09_027_LAST_ADMIN`/`09_053_GUARD` 等错误解释。
- **状态机与交互状态**：`lib/stateMachine.ts` 与后端 `state.rs` 各机边一致（含员工休假点离职用 `SM0905-1-A04` 由后端映射 `A05` 的契约事实）。所有页面具备骨架/加载、空数据（带获权新建入口）、筛选无结果（清空条件）、403/404 失权态、按钮提交锁与幂等防重；状态机动作只按当前状态显示适用边，条件未满足禁用并显示原因；`412/428` 提供刷新重取与新旧对照，`409` 保留非敏感输入并提示原单冲突，`422` 显示 `errors[].field/message` 行级定位。关闭有未保存修改的抽屉/确认框均先确认。

### 11.3 本轮页面清单（15 个，只实现获批范围）

| 页面编号 | 页面名称与路由 | 主要接口编号 |
|---|---|---|
| UI-09-05 | 登录及多因素验证 `/login` | API-09-008、009、028（及客户端内 `/auth/me`）；OIDC 按钮禁用说明（API-09-033/034 未实现） |
| UI-09-06 | 激活与密码重置 `/activate`（三步卡） | API-09-012（明确标注 API-09-029/030 未实现） |
| UI-09-01 | 组织树与部门负责人 `/org/departments` | API-09-055、001、035、002、056、003、038、039 |
| UI-09-02 | 岗位与默认角色 `/org/positions` | API-09-057、004、040、041、085（G05），API-09-058 服务端回读 |
| UI-09-03 | 员工档案与任职 `/org/employees` | API-09-059、005、036、060、006、007、042、043、044、045 |
| UI-09-04 | 账号处置与设备退出 `/org/accounts` | API-09-063、011、027、051、020、086（G06）、013 |
| UI-09-14 | 角色与限时授权 `/org/roles` | API-09-067、019、037、068、053、054 |
| UI-09-15 | 权限矩阵与实际核验 `/org/permissions` | API-09-069、021、022（权限矩阵表与记录级核验独立呈现） |
| UI-09-16 | 调岗离职交接 `/org/handovers` | API-09-061、062、023、046、047、048、049（说明 API-09-024 未实现） |
| UI-09-12 | 切换企业与站点 `/portal/contexts`（顶栏亦可进入） | API-09-087（G08）、018；员工跨站走退出后带 `X-Site-ID` 重登录（B1-R15） |
| UI-15-01 | 企业初始化与主体 `/settings/company` | API-15-069、068、001、042、043、128（G18） |
| UI-15-04 | 参数版本与影响预览 `/settings/parameters` | API-15-003、004、046、047、072（路径按后端 `/staff/records/sys-setting`） |
| UI-15-05 | 工作日历 `/settings/calendars` | API-15-006、073、074（例外列表回读）、129（G19） |
| UI-15-07 | 字典管理（仅字典项） `/settings/dictionaries` | API-15-077、034、041、050、051、107；不含自定义字段 `sys-field` |
| UI-01-14 | 站点管理与品牌资料（B1 子集，入口在系统设置「站点配置」） `/settings/sites` | API-01-083、010、034、139（G29）、036–040 中后端 `SM0101-1` 支持的动作 |

- 明确未做（获批范围外/后端未实现）：客户注册/邀请/审核全流程、UI-09-11/13/17、UI-15-02/03/06/08–23 其余页、模块 16、装修/发布/域名/素材上传、在线审批中心建单。`sys-audit` 虽后端可读，但本轮获批页面清单未列审计页（UI-15-20），故未单独新建审计菜单页，严守「只做获批页面」。

### 11.4 验证结果摘要（适配后端修复 `4f996ef` 后的前端回归）

- **CI 复核（GitHub Actions）**：03 后端修复基线提交 `4f996ef`（文档 `7de9fc3`）CI `51591889012` 四项全绿（用户转交信息）；本轮 04 前端适配实现提交 `8fea3a068ffaaf138889885b1511996ccf0d9c96` 的 CI 运行 [`51594957812`](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/51594957812) 四任务全部 `success`（文档与基线检查、探测业务目录、Node、Rust）：Node 任务（pnpm 10.12.4 + Node 24）执行 `--frozen-lockfile`、类型检查、9 个测试文件 **58 项测试**与覆盖率门槛、`vite build` 全通过；Rust 任务配置未改且格式/clippy/迁移校验通过，测试 **8 集成 + 16 单元 = 24 项通过 / 0 失败**（前端 58 项另计，不并入 Rust 口径）。后续台账回写提交自身的 CI 运行号随交付汇报给出。
- **本地门禁**：`vue-tsc --noEmit` 通过；`vite build` 通过（无 `@ts-ignore`、无降低检查级别）；`RUSTUP_TOOLCHAIN=stable cargo fmt --all -- --check` 通过（本轮未改任何 Rust 代码）。
- **单元与组件测试**：Vitest 3 共 **9 个测试文件、58 项测试全部通过**。新增覆盖：`http.ts` 内存缺失经 `recoverCsrf` 恢复、`CSRF_FAILED` 强制重取并沿用同幂等键自动重试一次、重试仍失败最多一次后回调报错、`apiRequest` 提取响应头 `X-CSRF-Token`；`session` store 的 `me.csrf` 刷新恢复、空间切换头+`me.csrf` 恢复、`recoverCsrf` force 与并发去重及失败返回 null；新增 `PositionsView` 组件测试验证 `API-09-058` 服务端列表驱动“变更前”与保存后回读刷新。
- **覆盖率（强制门槛 ≥80%）**：`src/lib/**` 与 `src/stores/**` 合计行覆盖 **97.7%**、分支 **89.94%**、函数 **98.7%**（V8 报告 `All files` Stmts/Lines 97.7、Branch 89.94、Funcs 98.7）。
- **真实浏览器端到端回归（本地隔离环境，非部署）**：Chromium + Vite 同源代理 + 基于 `4f996ef` 重新编译的未修改 `hope-api` + 全新干净本地 PostgreSQL 18 库（迁移两次幂等、初始管理员引导、`check-separation` 通过）。**50/50 检查项通过，模拟 HTTP 响应接口数为 0（`simulatedHttpResponses: 0`）**。关键证据：
  1. **B1-FE-01 真实 409（已完全替代原模拟响应）**：`POST .../accounts/{id}/disable` 由真实后端返回 **HTTP 409 `code=09_027_LAST_ADMIN`，耗时 392ms**（远低于 8 秒断言上限）；弹窗驻留显示“最后管理员保护”并保留原因输入；随后 `GET /auth/me` 立即 **200**（无死锁/锁残留）；`sys_audit` 拒绝审计落库（`denyAuditRows >= 1`）。截图 `12-last-admin-protection-409.png` 为真实响应截图。
  2. **B1-FE-02 三来源与刷新/切换恢复**：匿名 `GET /auth/csrf` 返回 **401 `09_032_SESSION`**；登录后 `GET /auth/csrf` 200 带 `Cache-Control: no-store` 且 `data.csrf === auth/me.csrf`；浏览器 `reload()` 后由 `me.csrf` 恢复内存 CSRF、页面无“写入需重新验证”提示，不重新口令直接 PATCH 字典项返回 **200** 且请求 `X-CSRF-Token` 与 `/auth/csrf` 返回值一致；客户空间切换响应体严格仅 `customer_id`/`site_id`（符合 B1-R11）、响应头 `X-CSRF-Token` 存在且 Cookie 轮换，界面显示“新防伪令牌已恢复”，随后**不重新口令立即再次切换回原空间返回 200**，新 Cookie 与 `X-CSRF-Token` 再次轮换。截图 `25-after-reload-csrf-restored-write.png`、`27-customer-context-switched.png`、`27b-customer-switched-back-without-reauth.png`。
  3. **B1-FE-04 日历例外回读**：`PUT .../exception` 200 后，列表 `API-15-074` 正常读取，月历 2026-12-26 格显示“调休上班”、例外明细表出现该行（1 行），页面无回显受限告警；随后新建 rev 2 锁定 rev 1 并禁改例外正常。截图 `21-calendar-exception-day.png`、`22-calendar-locked-version.png`。
  4. **B1-FE-06 岗位角色回读**：`GET /records/org-position-role` 返回 **200**，页面无 404 未开放提示；G05 保存“销售”角色 200 后重开抽屉，“变更前（服务端 API-09-058 回读）”显示“销售”且无差异时保存按钮禁用。截图 `10-g05-saved.png`、`10b-g05-server-readback.png`。
  5. **全局安全与视觉不变量**：`hope_session` 为 `HttpOnly; Secure` 且 `document.cookie` 不可读、localStorage/sessionStorage 为 0；全程 0 个 `Bearer` 头请求、所有写请求均带 `Idempotency-Key` 与 `If-Match`、会话内非豁免写请求 `X-CSRF-Token` 0 违规；1920/1440/1280/1024/768/390 六档响应式无页面横向溢出、每页单一 `h1`。
- **仍为本地模拟/夹具（非模拟 HTTP 接口响应，明确区分）**：一次性凭据仅从本地 `sys_delivery_outbox` 表读取以模拟带外投递渠道（界面与 API 响应本身不返回 proof）；模块 10 审批单与审计员/管理员预置角色绑定使用明确标注的本地 SQL 夹具。35 张本轮干净全页截图、`e2e-results.json` 与可复跑脚本保存在可核验共享证据目录 `/home/trae/b1-frontend-evidence/`（未提交入仓库；已清理旧的模拟 409 截图，不与历史结果混淆）。

- **仍保持登记的剩余缺口（本轮范围外/非阻断）**：`B1-FE-03`（退出 `logout` 不发送清 Cookie `Set-Cookie`，服务端已撤销会话使旧 Cookie 访问 `/auth/me` 返回 401，前端维持内存清理与提示）、`B1-FE-05`（主体硬隔离 `sys_entity`/`sys_profile` 目标隔离键导致新建非当前主体不可见/不可流转，前端维持暂停跨主体默认主体切换编排并待 02 裁决）、`B1-R13–R16`、`outbox` 投递边界，`B1-FE-07–B1-FE-11` 已适配的非阻断文档/接口细节差异，以及 `B1-ACC-03` 测试缺口（新增日历例外/岗位角色两个资源未单列越权 403 负向集成用例；e2e 未单列受限账号直访受限路由 403；`simulatedHttpResponses: 0` 为脚本常量而非自动计数；均为非阻断，后续批次补强测试，本轮不改实现代码）。

## 12 B2 获客与销售契约与实现（分支 `b2/backend`，基线 `b1/platform` 787687e）

> 范围：负责人批准 B2（模块 01 官网管理、模块 02 CRM 客户管理、模块 13 与 CRM 相关的待办子集）及 02 P0 A 方案最小补充。不合并 main、不打 tag、不部署、不接生产库。契约依据《数据库详细设计 V1.0》§01/§02/§13.02、《API 接口详细设计 V1.0》模块 01/02/09/13/15 与正式需求 01 §1/§2；与正式文档冲突处按正式文档为准，并以 02 已批 P0 A 方案覆盖，差异见 §12.8。

### 12.1 数据表与迁移（只追加，含回退）

- `migrations/20261224000400_b2_cms_crm.sql`
  - 模块 01：24 张 `cms_*`（`cms_site` 为 B1 既有）——`cms_domain`、`cms_page`、`cms_component`、`cms_template`、`cms_page_version`、`cms_directory`、`cms_content`、`cms_model`、`cms_content_version`、`cms_content_link`、`cms_release`、`cms_release_item`、`cms_media`、`cms_media_ref`、`cms_form`、`cms_campaign`、`cms_prompt`、`cms_submission`、`cms_visit_event`、`cms_seo_rule`、`cms_seo_issue`、`cms_chat`、`cms_chat_line`、`cms_campaign_cost`；全部按库设计字段/检查/索引生成，跨批次尚未建表的外部引用（`pr_product/pr_edition/pr_release/pm_project/ai_conversation`）保留逻辑键。
  - 模块 02：31 张 `crm_*`——`crm_lead`、`crm_customer`、`crm_contact`、`crm_contact_method`、`crm_customer_contact`、`crm_tag`、`crm_customer_tag`、`crm_intent`、`crm_inquiry`、`crm_conversion`、`crm_pool`、`crm_route_rule`、`crm_route_member`、`crm_assignment`、`crm_protection`、`crm_review`、`crm_collaborator`、`crm_follow`、`crm_follow_revision`、`crm_follow_plan`、`crm_pipeline`、`crm_stage`、`crm_opportunity`、`crm_opp_contact`、`crm_opp_product`、`crm_stage_event`、`crm_demo`、`crm_quote`、`crm_quote_line`、`crm_demo_participant`、`crm_quote_delivery`。
  - 模块 13 子集：`desk_todo`（最小字段集，按 B2 待办联动需要使用 `object_type/object_id/node_key/round_no/account_id/title/urgency/due_at/status/finished_at/previous_id/row_version`）；其余工作台表属 B6。
  - 外键补齐：`cms_site.logo_id/dark_logo_id/icon_id → sys_file(id)`、`cms_site.published_id → cms_release(id)`、`iam_member.customer_id → crm_customer(id)`。
  - 内置权限规则：`org_admin` 全量 `cms_*/crm_*/desk_todo`；`site_operator` 新增 `cms_*`（除 `cms_site` 基础动作沿用 B1）；`sales` 12 类 CRM 资源 `self_and_collab` 允许 + `crm_pool:claim` 全授权 + 显式禁止 `crm_lead:assign`、`crm_customer:transfer`、`crm_customer:collaborator`（主管专属动作）；`sales_manager` 全授权；`customer_member` 增 `portal:site_code`。
  - 回退：`scripts/db/b2_cms_crm_rollback.sql`（删除 B2 规则、补书外键、按依赖逆序删表，并删除 `_sqlx_migrations` 版本 20261224000400；须先于 B1 0003/0002 回退执行）。
- `migrations/20261224000500_b2_supplement.sql`（P0 A 方案最小补充）
  - 最小产品表：`pr_product`、`pr_edition`（仅 B2 演示/意向产品引用所需字段，不提前做模块 07 全量），补 `crm_intent.product_id`、`crm_opp_product.product_id/edition_id`、`cms_form.product_id`、`cms_content.product_id` 外键。
  - 受控文件最小结构：`sys_upload`（员工上传会话）、`sys_file_blob`（受控文件内容，`db://files/{id}` 最小存储实现；生产替换为对象存储直传）；补 `sys_file/pr_product/pr_edition/sys_upload` 角色规则与 `customer_member` 的 `crm_quote:read/confirm`。
  - 回退：`scripts/db/b2_supplement_rollback.sql`（须先于 `b2_cms_crm_rollback.sql` 执行）。

### 12.2 已落地接口与状态机

- 官网管理（模块 01）
  - 公开：`GET /api/v1/internal/site/render`（API-01-001，仅已核验域名且站点运行中，读取当前生效发布快照）、`GET /api/v1/public/forms/{id}`（API-01-003，仅启用且有效期内）、`POST /api/v1/public/forms/{id}/submissions`（API-01-004，`Idempotency-Key` 请求作用域幂等，原始留资独立保存，按匹配规则新线索/追加未转化线索/挂已有客户）。
  - 员工：站点复制 `POST /staff/sites/{id}/copies`（API-01-011）；域名申请 `POST /staff/sites/{id}/domains`（API-01-012）；页面建档/修改 `POST /staff/definitions/cms-page`（API-01-030）、`PATCH /staff/records/cms-page/{id}`（API-01-035）；装修草稿 `POST /staff/sites/{id}/page-versions`（API-01-013，禁止 `<script>`/事件处理器，保存不覆盖线上）；内容版本 `POST /staff/content-versions`（API-01-016）；表单版本 `POST /staff/sites/{id}/forms`（API-01-018）；发布批次 `POST /staff/sites/{id}/releases`（API-01-022，原子切换当前快照、旧批次改 `replaced`）；恢复历史 `POST /staff/releases/{id}/restore`（API-01-023，新建批次并记录 `rollback_id`，不覆盖历史）；版本/表单/咨询动作 `POST /staff/actions/cms-page-version|cms-content-version|cms-content|cms-form|cms-submission/{id}/{action}`（SM0106-1/SM0108-1/SM0110-1/SM0116-1/SM0119-1）。
  - 通用记录列表/详情：`cms-domain/page/page-version/content/content-version/release/release-item/form/submission` 等已加入 `map_resource` 与 `load_target`，逐对象鉴权与站点隔离生效。
- CRM 客户管理（模块 02）
  - 线索：新建 `POST /staff/leads`（API-02-002，含意向产品 `crm_intent`）；批量分配/转交 `POST /staff/leads/assignments`（API-02-003，首分配启动 24h 计时+待办，转交待办标识/时限不变）；修改 `PATCH /staff/records/crm-lead/{id}`（API-02-030）；转化 `POST /staff/leads/{id}/conversion`（API-02-006，仅 `valid` 线索一次转化）；业务动作 `POST /staff/actions/crm-lead/{id}/{action}`（SM0201-1 A02–A11 与 SM0201-2 A03 入池，保护期内拒绝）；合并 `POST /staff/leads/{id}/merge`（P0-4，保留原咨询与来源，`merged_to` 标记）。
  - 客户：登记 `POST /staff/customers`（API-02-007）、修改 `PATCH /records/crm-customer/{id}`（API-02-031）、全景 `GET /staff/customers/{id}/overview`（API-02-008，联系人脱敏）、联系人 `POST /staff/customers/{id}/contacts`（API-02-009，主联系人同事务切换）、保护 `POST /staff/customers/{id}/protections`（API-02-012）、协作 `POST /staff/customers/{id}/collaborators`（API-02-011）、转交 `POST /staff/customers/{id}/transfer`（API-02-023）；协作申请/归属申诉/删除申请最小接口 `POST /staff/collaboration-requests`、`POST /staff/ownership-appeals`、`POST /staff/customers/{id}/delete-requests` 与裁定 `POST /staff/actions/crm-review/{id}/{action}`（API-02-060/061/062，SM0216-1 A01/A02/A03；删除通过仅置 `deleted_at` 进回收站，不物理删除）。
  - 跟进与待办：登记 `POST /staff/follows`（API-02-013，实际尝试/有效沟通判定，CT-B01 首次真实拨号起算 7 天，后续未接通不顺延，有效沟通按实际发生时间重算并完成首次响应待办；补录不改写历史，更正 `POST /staff/follows/{id}/revisions` API-02-022 追加修订）；跟进计划 `POST /staff/follow-plans`（API-02-014，不算实际跟进）与动作 `sm0220-1-a01/a02`（完成须关联同对象跟进，取消关闭）；`desk_todo` 分配生成、转交更新、有效响应/转化办结、入池/回收作废；`GET /staff/desk/todos`（API-13-003）、`GET /staff/desk/todos/{id}/target`（API-13-004）。
  - 商机与报价：商机 `POST /staff/opportunities`（API-02-015）、修改 `PATCH /records/crm-opportunity/{id}`（API-02-033）、阶段 `POST /staff/opportunities/{id}/stage`（API-02-016，禁止手工确认成交 `02_016_WON`，跳阶/输单原因校验，阶段轨迹 `crm_stage_event`）、动作 `sm0223-1-a01/a02/a06`；报价 `POST /staff/opportunities/{id}/quotes`（API-02-018，`BigDecimal/NUMERIC` 精确计算，行/整单优惠仅扣一次，版本追加不改历史）；报价动作 `sm0228-1-a01/a02/a03/a09/a10`（当前有效版本唯一）；报价投递 `POST /staff/quotes/{id}/deliveries`（API-02-019，服务端生成 `delivery_id` 并落库接收成员/访问摘要）；客户查看/确认 `GET /portal/quotes/{id}`（API-02-020，响应下发当前成员有效投递的 `delivery_id`，不返回访问令牌明文）、`POST /portal/quotes/{id}/confirm`（API-02-021，仅接收人，`delivery_id` 可不传由服务端按接收成员匹配并校验归属；确认不视为签约）；咨询交接人工核实 `POST /staff/actions/crm-inquiry/{id}/sm0209-1-a01|a02|a03`（P0-4 A：同时命中客户与未转化线索进入 `crm_inquiry.result='review'`，人工确认新建/追加/判无效并同步原提交处理状态）；产品最小只读目录走通用记录 `GET /staff/records/pr-product|pr-edition`（0005 预置种子，管理页留 B4）。
  - 公海：建池 `POST /staff/definitions/crm-pool`（API-02-026）、领取 `POST /staff/pools/{id}/claims`（API-02-005，行锁+条件更新+版本复核，并发仅一人成功，日上限/持有上限/冷却期/范围校验）、停启用 `sm0211-1-a01/a02`；Worker 已接入 `hope_crm::crm::reclaim_due`（到期待分配线索/潜在客户回收，保护期、已成交/终态、冲突跳过，`SKIP LOCKED` 并发安全）。
  - 受控文件与导出（P0-3 A 版最小）：`POST /staff/uploads`（API-15-007）、`POST /staff/uploads/{id}/complete`（API-15-008，校验长度/摘要，A 版最小流式 base64 上传）、`GET /staff/files/{id}/content`（API-15-009，逐次重验权限与状态并写审计）、`POST /staff/exports`（API-15-013，按数据范围与字段策略生成 CSV 并落受控文件，返回 202；不可导出字段拒绝 `15_013_FIELD`）。
- 状态机落地：SM0101-1（B1 站点复用）、SM0106-1 页面版本、SM0108-1 内容主档、SM0110-1 内容版本、SM0116-1 表单版本、SM0119-1 原始咨询、SM0201-1 线索、SM0201-2 线索入池、SM0202 关联客户（保护期/协作/转交）、SM0208-1 跟进计划、SM0211-1 公海池、SM0216-1 复核、SM0223-1 商机、SM0228-1 报价版本；状态边以外返回 422 `01_000_STATE`。

### 12.3 B1 收口与缺陷修复（本批已落地）

- `B1-FE-03`：`logout` 成功及幂等重放响应发送 `Set-Cookie: hope_session=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0`；`it_09_01` 增补响应头与注销后旧令牌 401 断言。
- `B1-FE-05`：`isolation_ok` Staff 对 `sys_entity/sys_profile` 不作为主岗主体硬隔离；`load_target` 两资源 `entity_id=None`，按 `org_admin` 规则与主体范围控制；`it_b1_fe05_entity_profile_scope` 覆盖其他主体可见/停用启用/默认主体切换；P0-5 新主体初态停用（`active=false`），财务复核后经 `sm1501-1-a02` 启用。
- `B1-R13`：`with_allowed_customers` 在鉴权路径按有效允许规则 `scope_spec.customer_ids` + 有效 `crm_collaborator` 填充员工可访问客户清单（不在登录路径增加查询）；补显式客户范围规则与协作正向测试。
- `B1-R14`：审计范围谓词对具备全授权 `sys_audit` 读取规则的审计员，在站点闭合内可见未知账号登录拒绝与客户域事件（无主体历史行仍仅本人可见，不整体放行）；补审计 API 正负向可见性测试。
- `B1-R15`：实现 `POST /portal/site-codes`（API-09-025，5 分钟一次性码、仅存摘要）与 `POST /auth/site-codes/exchange`（API-09-026，一次性核销、建立目标站点独立客户 Cookie；同键重放不新建会话，新键复用已核销码 409 `09_026_CODE`）；`POST /portal/context` 响应增加 `row_version`，旧令牌撤销后同幂等键重放返回同一目标上下文并轮换有效令牌。
- `B1-R16`：`redact_json` 敏感键补 `legal_no/billing/tax_no`，证件号类字段掩码；集成测试验证实体 `legal_no/billing` 不落审计明文。
- 字段权限缺陷修复：`FIELD_SENSITIVE` 增补 `wechat/address/demand/expected/discount` 及后缀规则，显式键名匹配避免 `contact_id` 误掩；`methods[].value` 嵌套数组按 `methods.value`/`methods`/`value` 字段策略默认掩码（hidden 移除、full 明文）；`exports` 复用字段策略；前端 `hasPermission/hasResourceAction` 改 fail-closed，并同步后端 B2 权限目录（`apps/admin-web/src/lib/permissions.ts`）；`sales` 角色在 0004 起具备 CRM/文件/产品允许规则，测试断言规则数 > 0 与 `auth/me` 权限点。

### 12.4 TBD-32 统一枚举值清单（供 04 联调）

- 站点状态（`cms_site.status`）：`draft`、`active`、`maintenance`、`disabled`、`recycled`、`deleted`（B1 SM0101-1）；新站点初态 `draft`。
- 页面状态（`cms_page.status`）：`draft`、`live`、`recycled`；页面版本状态：`draft`、`review`、`rejected`、`ready`、`published`、`archived`。
- 内容主档状态：`draft`、`active`、`archived`；内容版本状态：`draft`、`review`、`rejected`、`ready`、`published`。
- 发布批次状态：`active`、`replaced`、`cancelled`、`failed`；域名核验：`pending`、`verified`、`failed`、`released`。
- 装修组件类型示例（最小）：`hero`、`rich`、`product_list`、`case_list`、`form_block`、`footer`；禁止可执行脚本/事件属性。
- 表单状态：`draft`、`active`、`disabled`；表单字段类型：`text`、`textarea`、`mobile`、`phone`、`email`、`select`、`checkbox`、`radio`、`consent`；字段映射（mapping）：`person`、`phone`、`mobile`、`email`、`wechat`、`company`、`region`、`industry`、`demand`、`product_ids`、`credit_code`。
- 原始咨询处理状态（`cms_submission.process_state`）：`pending`、`success`、`failed`、`invalid`；来源 source：`form`（B2）；交接结果（`crm_inquiry.result`）：`created`、`appended`、`linked_customer`、`failed`（B2 实现前两者，客户命中记 `appended` 并带 `customer_id`）。
- 线索状态（`crm_lead.status`）：`new`、`working`、`deferred`、`valid`、`converted`、`invalid`；分配状态 assignment：`pending`、`assigned`、`pool`。
- 客户类型 kind：`enterprise`、`individual`、`government`、`other`（最小集）；生命周期：`prospect`、`intention`、`won`、`lost`、`dormant`；归属：`private`、`pool`。
- 联系人角色 roles：`decision_maker`、`purchase`、`user`、`finance`、`technical`、`primary`、`other`；联系渠道 kind：`phone`、`mobile`、`email`、`wechat`、`landline`、`other`。
- 跟进方式 method：`phone`、`mobile`、`landline`、`wechat`、`email`、`visit`、`onsite`、`meeting`、`demo`、`note`、`reminder`、`ai_summary`；结果 outcome 示例：`未接通`/`no_answer`、`有意向`、`客户回复有效`、`拒绝`、`内部备注`。
- 跟进计划状态：`open`、`done`、`cancelled`；商机状态：`open`、`paused`、`won`、`lost`；阶段结果 outcome：`open`、`won`、`lost`（`won` 仅 B3 生效合同触发）。
- 报价状态：`draft`、`pending`、`active`（当前有效）、`confirmed`、`void`（`confirmed` 不视为签约）；报价投递渠道 channel：`portal`、`wechat`、`email`、`sms`、`link`。
- 公海池 kind：`lead`、`customer`；归属流水 action：`assign`、`transfer`、`pool`、`claim`、`reclaim`、`merge`。
- 复核 kind：`protection`、`collaboration`、`ownership`、`delete`、`duplicate`；状态：`pending`、`approved`、`rejected`、`withdrawn`。
- 上传会话状态：`pending`、`ready`、`failed`、`expired`；文件安全分级 `security_class`：`public`、`internal`、`private`（B2 默认 `private`）。
- 权限动作编码：B1 见权限目录；B2 增补 `sm0106-1-a01/a02/a03/a04`、`sm0108-1-a01/a02/a03`、`sm0110-1-a01/a02/a03/a04`、`sm0116-1-a01/a03`、`sm0119-1-a03/a04`、`sm0201-1-a02~a06/a08~a11`、`sm0201-2-a03`、`sm0211-1-a01/a02`、`sm0216-1-a01/a02/a03`、`sm0220-1-a01/a02`、`sm0223-1-a01/a02/a06`、`sm0228-1-a01/a02/a03/a09/a10`。
- 统一字段策略 modes：`full`、`masked`、`hidden`；未配置时敏感字段默认 `masked`，显式 `hidden` 移除键，`full` 仅授权规则显式配置时生效。

### 12.5 迁移与回退演练

- 0004/0005/0006/0007/0008 均为追加迁移；CI 以迁移账号执行幂等迁移与账号分离校验；`it_15_04` 已按「0008 → 0007 → 0006 → 0005 → 0004 → B1 0003/0002 回退 → 重新迁移」演练，断言各表/列移除与恢复（§14.3）。
- 生产回退须逐次另批；先备份并经负责人批准，按 `b2_supplement_rollback.sql` → `b2_cms_crm_rollback.sql` 顺序执行，保留 `sys_audit` 历史；回退将删除 B2 业务数据，执行前须确认无已验收数据或已备份。

### 12.6 测试与验证（真实 PostgreSQL 18，独立隔离库/用例）

- 单元：`hope-core` 权限/字段策略/脱敏（含 `contact_id` 不误掩、`wechat/address/demand/expected/discount` hidden、`methods[].value` 掩码/full）、`hope-crm` 脚本安全/编号/CT-B01 跟进分类/报价十进制精确计算、其余既有单元全部通过。
- 集成：
  - `b1_integration.rs`（既有 8 项，真实 PostgreSQL 18）全部通过，含 B1-FE-03 注销响应头断言、B1-R15 切换响应新增 `row_version`、回退顺序演练；
  - `b2_integration.rs`（8 项）：`it_b1_fe05_entity_profile_scope`、`it_b1_r13_r14_r16_closure`、`it_b1_r15_site_code_and_switch_idempotent`、`it_01_cms_release_snapshot_and_site_isolation`、`it_01_form_submission_crm_flow`、`it_02_crm_assign_follow_timing_pool_protection_todo`、`it_02_crm_conversion_opportunity_quote_and_rbac`、`it_b2_p0_files_quote_confirm_review_product`。
  - 覆盖：越权（销售无主管动作/跨站页面写入/他人文件与导出/未协作客户商机）、跨站隔离、幂等重放（表单提交/分配/上下文切换/报价创建/一次性码）、状态机非法边、发布快照一致性（草稿不覆盖线上/恢复新建批次/旧批次 replaced）、并发领取仅一人成功、公海保护期与 Worker 回收、CT-01 待办转交不重置、CT-B01 有效跟进计时。
- 本地验证命令：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace --all-features`（真实 PG18 隔离库）、`pnpm -r --if-present typecheck/test/build`（CI 执行）。

### 12.7 顺延项（P0-1：§18 按本批可独立实测项判定）

- 已登记顺延、不硬凑通过：合同签约/变更/生效触发商机成交（B3）；回款与应收、财务对账（B4）；AI 销售助手/知识检索智能体（B5）；模块 09 客户注册审核与缺失申请接口深化（B5/B6）；模块 10 审批中心与审批创建接口（B5）；产品演示日程/参与人（P2 补充已落地，见 §14.3）；自定义字段、批量导入批次（B6）；报价订单/签约转化与客户中心续费（B3/B4）；定时发布调度 Worker（表/字段已建，当前即时发布，定时发布占位）；对象存储真实直传（当前 A 版最小流式上传/受控下载）；模块 13 团队待办汇总与其他节点（B6）。
- 与本批无关的旧边界保持登记：outbox 投递适配器生产替换（部署前必须）、B1-ACC-03 测试缺口。

### 12.8 契约差异与正式文档冲突登记

| 编号 | 主题 | 正式文档 | 本批实现/裁定 | 依据 |
|---|---|---|---|---|
| B2-D-01 | 报价确认投递号 | API-02-021 字段表列 `delivery_id` 必填 | 仅接收人确认；`delivery_id` 服务端生成落库，确认接口可不传并自动匹配该成员有效投递；响应含 `confirmed_at`（兼容附带 `delivery_id`/`row_version`） | 负责人批准 02 P0-2，覆盖正式文档 |
| B2-D-02 | 新主体初态 | B1 创建主体默认启用 | P0-5：新主体 `active=false`（停用），财务复核后经 SM1501-1-A02 启用；跨主体 C 类本批不扩 | 负责人批准 02 P0-5 |
| B2-D-03 | 产品/文件/导出范围 | 模块 07 产品全量、模块 15 对象存储/导入导出批次 | 仅建 `pr_product/pr_edition` 最小表与引用外键；最小流式上传 `sys_upload` + `sys_file_blob`、受控下载需逐次鉴权、导出为 CSV 落受控文件（未建 `sys_io_batch` 异步批次/重试） | 负责人批准 02 P0-3 A 版 |
| B2-D-04 | 复核最小接口 | 模块 02 归属/查重与合并等部分页面接口较全 | 新增协作申请/归属申诉/客户删除申请/线索合并最小接口，统一进入 `crm_review`；裁定动作复用 API-02-060/061/062；删除只进回收站不物理删除；线索合并保留原咨询与来源 | 负责人批准 02 P0-4 A 版 |
| B2-D-05 | 模块 13 待办表 | 13.02 全字段设计（含对象路由/团队汇总等） | B2 仅建最小字段集并落地个人待办列表/目标入口；团队待办与其他节点表属 B6 | 批准范围「模块 13 中与 CRM 相关的待办子集」 |
| B2-D-06 | CRM 资源隔离键 | AGENTS「隔离站点、主体、客户、员工」 | CRM 业务对象不按「员工会话客户租户键」硬隔离，客户归属由数据范围（self/collab/manager）+ 逐对象鉴权 + 站点/主体隔离控制；`iam_member` 等客户归属对象仍要求 `allowed_customer_ids` | B1-R06 语义保持，避免把所有销售锁死 |
| B2-D-07 | 报价作废动作编码 | API-02-077 目录登记 `sm0228-1-a09` | 服务同时接受 `sm0228-1-a09`（草稿作废）与 `sm0228-1-a10`（当前有效版本作废），按当前状态校验 | 状态机矩阵 SM0228-1 |
| B2-D-08 | 字段敏感清单 | 正式需求未逐字段列出 `wechat/address/demand/expected/discount` | 按 02 缺陷清单纳入默认掩码敏感键；`contact_id` 为外键不掩码；`methods[].value` 默认掩码 | 负责人/02 缺陷修复要求 |
| B2-D-09 | 表单提交缺联系方式 | API-01-004 未明确缺联系方式错误 | 原始提交仍保存，CRM 流转记 `failed` 并可经 `sm0119-1-a03` 重试；不向访客泄露原因。2026-12-25 复核 01 正式需求 §1.7/§2.4 与 SRS §1.7/§2.3 后固化（撤销 edc55a9 的 422 前置拦截），详见 §14.6 B2-D-15 | 正式需求「原始咨询独立保存、缺少有效联系方式可留存不直接建线索」 |
| B2-D-10 | 销售角色规则 | B1 基线 `sales` 无规则（仅 `org_admin` 等） | B2 0004/0005 补齐 `sales` CRM/文件/产品规则与主管专属动作禁止规则，并同步权限目录与前端目录 | 02 缺陷「sales 无规则」 |
| B2-D-11 | `first_response_at` 口径（TBD-33） | 正式需求存在首次响应/有效沟通表述歧义 | 按「首次有效双向响应」：首次有效跟进（含有效销售沟通或客户回复）写入；未接通、备注、计划、通知、AI 摘要不写；`first_attempt_at` 单记首次真实拨号尝试 | 02 PRODUCT.md TBD-33 建议口径，B2 跟进计时测试锁定 |
| B2-D-12 | 转交待办标识（TBD-34） | CT-01 要求待办标识不变 vs DB U1 含 `account_id`/状态机转派 | B2 按负责人批准的 CT-01 语义：同一事项转交更新原待办责任人与标题，待办 id/时限不变、不新增第二条 open 待办；不采用 void+新行方案 | 本批任务说明「分配保护与公海/有效跟进计时」与 CT-01 |
| B2-D-13 | 人工核实确认接口 | 正式文档缺 `crm_inquiry` A01/A02 HTTP API | 补 `POST /staff/actions/crm-inquiry/{id}/{action}`（承载 SM0209-1 A01/A02/A03）；原提交同步 `success/invalid`；权限点 API-02-053 登记 a03，A01/A02 待 02 补正式编号 | 02 P0-4 A 建议 |

### 12.9 PC 后台（apps/admin-web）B2 前端实现、交互契约与收口记录（04 多端前端工程师）

> 状态：实现与隔离库自测/联调证据，**非 05 独立验收结论**（主进度表状态保持「待验收」）。  
> 分支：`b2/admin`（首版基点 `origin/b2/backend` `f391f67`，合并 `origin/b2/product` 生成 `549cd4c`；随后合并 `fe33f80` 生成 `1ebe469` 并经 `a308c94`/`ae727d0` 完成首轮 P2 放开；05 首轮验收「不通过，6 项阻断」提交 `7ff8311` 在案（报告原文见 `docs/QUALITY.md` §13，04 未改动该报告）；随后合并 `a1e817d`（含 `484013b` 与迁移 `0009`）生成 `b4b6b02`，最后合并 `origin/b2/backend` `612e24a`（实现 `328fef7`，含迁移 `0010`、权限收敛/同源校验/报价 A03 审批单/强制 If-Match 与 TECH §14.8）生成 merge 提交 `9617338`）。**未合并 main、未打 tag、未部署，未改动后端代码与契约，未改动 `apps/web`（Nuxt 官网/客户中心）目录**。  
> 合并冲突处理：仅 `docs/PROGRESS.md` 与 `docs/TECH.md` 文档冲突，采用并存保留后端行/§13、§14 与本行/§12.9 处理，代码零冲突。

#### 12.9.1 正式页面与本轮放开写入口对照（全部接真实后端路由）

- 页面路由与台账：模块 01 正式 27 页（11 员工页 + 12 访客核对页 + 4 客户中心页）、模块 02 正式 13 页（含 UI-02-13 报价客户确认只读视图）、模块 13 CRM 待办子集 2 页。页面编号与需求矩阵映射见 `src/lib/b2Catalog.ts`（`MODULE1_PAGES`/`MODULE2_PAGES`/`MODULE13_PAGES`）；UI-01-01~12 在后台提供已发布快照/草稿与规格核对视图（公开 SSR 归 Nuxt 前台任务），UI-01-10 提供真实公开表单沙盒。
- 写操作公共约束：所有 HTTP 写请求携带 `If-Match`（各接口真实基准行 `row_version` 或表单发布 `revision`，见下）与 `Idempotency-Key`（业务动作幂等作用域，成功后轮换，冲突/网络失败保留键重试）及内存态 `X-CSRF-Token`；按 `me.permissions` 裁剪（exact 优先、G09 目录未投影项 proxy + 首次 403 内存锁防重发）；直输无权限 URL 经路由守卫到 `/403` 且零业务请求。下表 1~14 项均已在本轮放开并在真实隔离库 Chrome E2E（E2E-23~32）逐项实测通过。

| # | 放开项 | 已接通的真实后端路由与尾码 | 权限与前置/If-Match 处理 | 验证场景 |
| --- | --- | --- | --- | --- |
| 1 | 域名修改与 SM0102-1 | `PATCH /staff/records/cms-domain/{id}`（`primary_flag`/`redirect_main`/`certificate_ref`）；`POST /staff/actions/cms-domain/{id}/sm0102-1-a04`（复验 failed→pending）、`a05`（verified 解绑）、`a06`（pending 解绑）、`a07`（failed 解绑）、`a08`（设/切主域） | `domain.update`/`reverify`/`setPrimary`/`unbind` 由 contractGap 放开为 proxy（`API-01-012/084`）；PATCH If-Match=域名自身 `row_version`；仅 `verified` 可切主域（非 verified 服务端 409 `01_012_PRIMARY` 实测）；解绑原主域后服务端顺位递补其余 verified 主域实测通过；新建勾选 `primary_flag` 也不抢旧主域实测通过 | E2E-23 |
| 2 | 栏目建档、PATCH 与启停 | `POST /staff/sites/{id}/directories`；`PATCH /staff/records/cms-directory/{id}`（`title`/`parent_id`/`position`/`terminal`/`page_id`）；`POST /staff/actions/cms-directory/{id}/sm0107-1-a01`（停）/`a02`（启） | `cmsDir.create`/`update`/`sort` 与启停 proxy（`API-01-085/030`）；PATCH If-Match=`row_version`；「上移/下移」为真实 `position` PATCH（同时写 `sort` 列），非本地假拖拽；物理删除接口未提供，如实仅提供启停说明；修复 `buildTree` 包装节点导致的树行按钮 id 映射 | E2E-24 |
| 3 | 页面 `sm0103-1` 上下架/回收/恢复 | `POST /staff/actions/cms-page/{id}/sm0103-1-a01`（draft→live）/`a02`（offline→live）/`a03`（live→offline）/`a04`（offline→recycled）/`a05`（draft→recycled）/`a06`（recycled→draft） | `page.online`/`offline`/`recycle`/`restore` proxy（`API-01-030/035`）；首页无其他 live 替代首页时 `a03` 前端禁用且服务端 409 `01_044_GUARD` 实测；未发布站点草稿上线 `01_043_GUARD` 提示 | E2E-24 |
| 4 | 素材登记 `POST /staff/media` | `POST /staff/media`（`file_id`/`folder`/`name`/`alt_text`） | `media.create` proxy（`API-15-007` 或 `API-01-083`）；上传对话框支持「登记到素材中心」与独立登记入口；同幂等键重放 DTO 与首响应完全一致实测通过；同 `file_id` 不同键重复登记返回 **422** `01_017_MEDIA`（后端 `state_conflict` 映射 422） | E2E-25 |
| 5 | 推广活动与渠道费用、弹窗启停 | `POST /staff/sites/{id}/campaigns`；`POST /staff/campaigns/{cid}/costs`；`POST /staff/actions/cms-prompt/{id}/sm0118-1-a01`（启）/`a02`（停） | 活动/费用 proxy（`API-01-083`）；窗口按 `starts_at/ends_at` 派生 SM0117-1；金额纯函数十进制校验（禁浮点、最多两位小数）；跟踪链接改用本站 verified 域名 + 服务端返回 `url` 拼接，**移除原 `.example.invalid` 假域名占位**；弹窗启停已放开，弹窗新建 POST 未挂载保持禁用说明 | E2E-25 |
| 6 | SEO 规则、202 扫描与进度轮询 | `POST /staff/definitions/cms-seo-rule`；`POST /staff/actions/cms-seo-rule/{id}/sm0121-1-a01`（停）/`a02`（启）；`POST /staff/sites/{id}/seo-scans`（**202** 受理）；`GET /staff/jobs/{job_id}/progress`；`POST /staff/actions/cms-seo-issue/{id}/sm0122-1-a02`（忽略）/`a03`（fixed 重开）/`a04`（ignored 重开） | SEO proxy（`API-01-083`）；跳转 `http_code` 限 301/302（307 服务端拒绝实测）、禁自指；规则创建后初态停用需手动启；提交 202 后前端每 800ms 轮询 `jobs/{job_id}/progress`（最多 25 次可手动重查），展示 `state`/`percent`/`scanned`/`issues` 与轮询次数并刷新问题列表（实测请求含对应 `job_id` 且返回 `succeeded`、`percent=100`、`scanned=1`）。A01 人工标已修复保持禁用（`484013b` 起后端对手工 a01 返回 422 `01_078_STATE` 拒绝，A01 仅系统复检在巡检范围内问题消失时自动置 fixed） | E2E-26 |
| 7 | 坐席 `sm0123-1`、回复与正文 | `POST /staff/actions/cms-chat/{id}/sm0123-1-a01`（转人工）/`a02`（接入）/`a03`（open 结束）/`a04`（routing 结束）/`a05`（human 结束）；`POST /staff/chats/{id}/replies`；`GET /staff/chats/{id}/transcript` | proxy（`API-01-008/083`）；回复仅在 `state=human` 且 `owner_id=本人 employee_id` 时开放，发送前重读列表取最新 `row_version`（`chat_reply` 每次递增版本，连续两次 UI 回复实测成功）；正文改用服务端 `transcript`（过滤 internal、游标分页），403/404 立即清空缓存写 `forbiddenResources` 内存锁；`a02` 独占冲突 `409 01_081_GUARD`、越权回复/正文 `403`、closed 后再发 `409 01_007_CLOSED` 均实测通过 | E2E-27 |
| 8 | 客户五维流转 `sm0202-*` | `POST /staff/actions/crm-customer/{id}/sm0202-1-a03/a04/a07/a08/a09`（生命周期）、`sm0202-2-a01/a02`（归属）、`sm0202-3-a01/a02/a03`（合作）、`sm0202-4-a01/a04/a07/a10`（风险） | 四维度独立规则 `customer.lifecycle/ownership/cooperation/risk` proxy（`API-02-031/079`）；`CustomerActionReq` 白名单（`reason`/`evidence_ids`/`receiver_id`/`until`）；`a07` 恢复成交强制填 `evidence_ids`（空时前端零请求拦截）；公海回收与转入、风险解除等全 UI 实测，跨归属销售乙越权调用 403 实测 | E2E-28 |
| 9 | 客户合并 `merge-requests` | `POST /staff/customers/{id}/merge-requests` → 生成 `crm_review(kind=merge, state=pending)` → 非申请人 `POST /staff/actions/crm-review/{rid}/sm0216-1-a01` | `crmMerge.submit` 为 **exact**（handler 鉴权 `crm_customer:update`）；`field_choices` 白名单对象与可选 `evidence_ids`；UI 明确「审批前不迁移关系」并实测；申请人自批服务端 403（前端按钮预禁用），非申请人主管 UI 裁定通过后同事务迁移联系人关系并将重复档写 `merged_to` 实测 | E2E-28 |
| 10 | 联系人 PATCH 与 `sm0205-1` | `PATCH /staff/records/crm-contact/{id}`（`name`/`preferred`/`methods`）；`POST /staff/actions/crm-customer-contact/{id}/sm0205-1-a01`（在职核实）/`a02`（unknown 离职）/`a03`（employed 离职） | `contact.update`/`employment` proxy（`API-02-009/031`）；PATCH If-Match 前重读 `crm_contact.row_version`；**防掩码写回保护**：默认不发送 `methods`（旧渠道不动），勾选全量替换时校验所有渠道为用户新录明文、含 `*` 掩码值零请求拦截（实测通过）；离职后 `employment=left`、`main_flag=false`、left 终态无复职按钮；`revoke_hint` 如实说明门户撤权另行处理 | E2E-29 |
| 11 | 协作者 `sm0217-1` | `POST /staff/actions/crm-collaborator/{id}/sm0217-1-a04`（future 撤销）/`a05`（active 撤销） | `collaborator.revoke` proxy（`API-02-011`，`sales` 被 deny 故仅主管/管理员可见）；按派生 term 选尾码，已撤销/到期禁用防重复；实测 `revoked_at` 写入与派生状态刷新 | E2E-29 |
| 12 | `/portal/members` 及停用 | `GET /portal/members`（游标分页聚合）；`PATCH /portal/members/{id}`（`department`/`job_title`）；`POST /portal/members/{id}/disable`（`reason`） | `portalMember.read`/`update`/`disable` 均 **exact** 映射 `API-01-132`/`133`/`134`（对齐 484013b `api.01.132/133/134` 目录点，不再误用 `API-09-087/088`）；**仅 `realm=customer` 且服务端返回 200 时才渲染成员表与编辑/停用按钮**（员工预览只读展示上下文不请求，避免预期外 403；员工直调 HTTP 返回 403 `01_132_MEMBER_SCOPE` 已实测）；切换企业上下文立即清空成员缓存并重拉；本人停用按钮禁用且服务端 409 `01_134_MEMBER_PROTECTED` 实测；停用另一成员后其真实登录会话访问 `/auth/me` 返回 **401**（会话撤销实证） | E2E-32 |
| 13 | 分配规则/成员、流程/阶段及动作 | `POST /staff/routing-rules`；`POST /staff/definitions/crm-route-member`；`POST /staff/actions/crm-route-rule/{id}/sm0212-1-a01`（启）/`a02`（停）、`crm-route-member/{id}/sm0213-1-a01`（暂停接单）/`a02`（恢复）；`POST /staff/definitions/crm-pipeline` 与 `/crm-stage`；`POST /staff/actions/crm-pipeline/{id}/sm0221-1-a01`（启）/`a02`（停） | 全部 proxy（`API-02-003`：`crm_lead:assign`，`sales` 被显式 deny 故普通销售 UI 隐藏配置写按钮且服务端直调 403 实测）；员工目录列表对 `mgr` 403 时提供手填员工 UUID 输入兜底（服务端强校验在职/`accepts_lead`）；阶段概率 `validateStageProbability` 字符串十进制校验（won 须为 1、lost 须为 0、禁 >1，单测与 UI 零请求拦截双重覆盖）；无可用接单成员时启用规则 409 `02_056_GUARD` 实测；**E2E 原 `crm_pipeline/crm_stage` SQL 夹具已改为真实 HTTP 建档并启用** | E2E-30 |
| 14 | 演示预约、改期与 `crm-demo` 动作 | `POST /staff/demos`；`POST /staff/demos/{id}/reschedule`；`POST /staff/actions/crm-demo/{id}/sm0227-1-a01/a02/a03/a04/a05/a06` | `demo.create` **exact**（`crm_opportunity:update`）；`demo.reschedule`/各动作 proxy（`API-02-033/078`）；改期 If-Match 前重读 `crm_demo.row_version`；实测同演示人重叠 409 `02_017_CONFLICT`、改期原场次 `moved` 与新场次 `prior_id` 链、`pending→booked→running→completed`（含 `conclusion` 写 `feedback`）以及 `absent`/`a05`/`a06` 取消全分支 | E2E-31 |

#### 12.9.2 幂等首响应快照、纵深防御与报价确认 409 口径（对应指令 2、3、5）

1. **幂等回放已返回首响应快照**（`fe33f80` 迁移 `0007` `sys_request.response_snapshot` + `finish_write_snapshot`）：E2E 不再使用 `c.backendDefect(...)` 兜底登记，E2E-16 直接硬断言：
   - 同 `Idempotency-Key`、同请求体重放 `POST /portal/quotes/{id}/confirm` 返回 200，`data` 键集合恰为 `confirmed_at,delivery_id,row_version`，规范化键排序后与首响应 `data` **完全一致**、`confirmed_at` 字符串值完全一致，**不含** `replayed` 标记与 `discount`/`seller_id`/`customer_id`/`terms`/`subtotal`/`total` 整行字段；`POST /staff/media` 重放 DTO 同形亦实测通过（E2E-25）。
2. **仍保留的本地投影与白名单（纵深防御，非规避回放）**：
   - `projectCustomerQuote`（`src/lib/b2Logic.ts`）在 UI-02-13 保留，代码注释与页面说明明确写明保留原因是**字段隔离纵深防御**（防止未来 DTO 扩展或调用方误传员工侧 `crm_quote` 整行导致内部折扣/成本/底价进入对客视图），**非为规避幂等回放差异**；新增非 `confirmed` 状态强制 `confirmed_at=null` 防御。
   - `maskSensitiveByDefault`（`src/lib/b2Types.ts`）保留作掩码纵深防御并注释说明：后端 `fe33f80` P1-4 已将 `landline`/`_landline` 与 `crm_contact_method.value` 纳入服务端掩码，前端仅在异常路径漏掩时兜底，不覆盖服务端已掩码或显式 `full` 的渠道值；对 PATCH 渠道替换另做「禁传含 `*` 值」写保护。
   - `findForbiddenQuoteKeys` 对客字段泄露自检保留为回归断言。
3. **报价确认非接收人 409 `02_021_STALE_QUOTE` 展示口径**：
   - E2E-16 正向断言：非接收人对**已确认**报价调 confirm（无论传/省略 `delivery_id`）均返回 **HTTP 409、`code='02_021_STALE_QUOTE'`**，`data=null` 且**整个响应文本不包含 `confirmed_at`**；对 active 报价确认同样 409。
   - 前端 `QuoteConfirmView.vue` 通过 `quoteAccessErrorCopy`（纯函数，单测覆盖）识别 `02_021_STALE_QUOTE` 与 `02_020_QUOTE_ACCESS`（409/403），显示专属告警 `[data-test="quote-access-error-alert"]` 明确说明「非投递接收人/版本失效时 409 且不返回 confirmed_at」，隐藏报价单与「客户确认时间」（E2E-16 `otherBodyText` 不含 `客户确认时间：` 实测）；员工侧详情仅在 `status === 'confirmed'` 且有 `confirmed_at` 时展示确认时间；`QuoteSheet` 同样加 `status` 条件保护。
   - UI-02-13 继续按派工保持**只读视图**（员工侧不代客确认，客户确认写接口由真实客户会话在 E2E 实测）。

**「重放返回整行」前端依赖全面重查结论（指令 5）**：逐项核查 `apps/admin-web/src/views` 与 `src/components` 所有写请求 `onSuccess`/`res.*` 读取（`site` 的 `row_version`、`pageVersion` 的 `page_id/revision`、`contentVersion` 的 `content_id`、`createCustomer` 的 `customer_id/id`、`convert` 的 `customer_id`、`addContact` 的 `contact_id`、`createOpportunity` 的 `opportunity_id`、`createQuote` 的 `quote_id/total/tax` 并以 `getRecord` 回读兜底、`quoteAction` 的 `status/row_version`、`delivery` 的 `delivery_id`、`follow` 的 `follow_id/actual_attempt/is_valid/reclaim_at`、`publicSubmit` 的 `receipt/message` 及 B1 日历/参数/复核字段），全部属于各 handler **首响应 `data` DTO 自身字段**（已核对 `b2.rs`/`crm.rs`/`cms.rs`/`sites.rs`/`settings.rs` 返回 `json!` 键），无一依赖回放才有的整表列；列表/详情均在成功后 `loadAll()` 或 GET 详情回读。新增视图均只从创建 DTO 读 `*_id` 再回读列表确认。另核对原 `public_submit` 旧回放分支调用的 `submission_receipt` 已不再使用，`receipt/message` 首响应 DTO 已含，回放快照与其同形。

#### 12.9.3 仍禁用顺延项、`484013b` 最终口径对齐与缺口台账（B2-QA-06 收口）

**顺延六项（强制保持禁用说明，前端不伪造成功，E2E-32 实测按钮禁用与零请求）**：

| 顺延项 | 前端禁用位置与实证 |
| --- | --- |
| 定时发布（Worker/调度） | 发布页 disabled `定时发布时间` 选择器（`data-test="scheduled-release-input"`），E2E-32 实测 `disabled=true` |
| PDF / Excel 导出 | 导出对话框 disabled `导出 PDF（顺延 B6）`/`导出 Excel（顺延 B6）` 按钮，原生 DOM click 实测 0 次 POST `/staff/exports` |
| 对象存储真实直传（OSS/OpenDAL） | 沿用受控 `uploads` base64 + SHA-256 落 `sys_file_blob`（private），文案明确非 OSS 直传 |
| 团队待办 SSE / 实时推送 | 待办页「团队」Tab 保持 disabled，不将本人数据冒充团队；访客 WS 走 REST 轮询 |
| 自定义审批中心（模块 10 / B5） | **报价 `sm0228-1-a03`（pending→active）前端保持禁用不绕过审批**（05 报告 B2-QA-03 指出后端 a03 未验审批凭据，归 03 在服务端修复；B5 顺延不豁免该边服务端守卫） |
| AI 服务（模块 12 / B5） | 坐席台与访客规格页常显「AI 未启用（B5）· 人工/留言降级」，无伪造机器人回复 |

**对齐最终后端 `484013b`（TECH §14.7 / B2-D-18~21）的最终口径（原 §12.9.3 观察 1~5 全部随后端修复落地而消除）**：

1. **`pending` 与 `pool` 数据范围（B2-D-21）**：
   - `pending`（待分配）线索**不再标记 shared**：普通销售 `self_and_collab` 列表不包含 `pending` 线索、直读详情返回 **403**；仅 `all_authorized`（主管/管理员）在列表可见并可执行分配。
   - 入池执行 `sm0201-2-a03` 后线索 `assignment='pool'`，成为公海池记录，此时才对销售只读/列表共享且手机号/固话等敏感字段默认掩码；写入/领取仍按行锁与 claim 权限。
   - 已修正 `e2e-b2-crm.mjs` E2E-08 原 `pending` 可见断言为上述最终口径，并用独立线索实测「`pending` 销售 403 → 入池 `pool` → 销售列表可见且详情 200 掩码」全链路；`LeadsView.vue` 空态文案、`b2Catalog.ts` G13/G20 说明同步更新，不再出现「销售可见未分配 pending/shared」的旧表述。
2. **单条 GET 恢复 200（`484013b` 必修 1，原 B2-FE-G25 消除）**：
   - `cms-domain`、`cms-directory`、`crm-contact` 单条路由已改 `get(...).patch(...)`，复用逐对象鉴权与字段掩码；E2E-24 直接断言三类单条 GET 均返回 **200**（非 405），且无权限销售访问 `cms-domain` 返回 **403**。前端 `getRecordOrList` 与 E2E `getRecordAny` 恢复直接 `GET /staff/records/{resource}/{id}`。
3. **演示完成自动生成有效跟进（B2-D-19，原 B2-FE-G24 消除）**：
   - `crm_demo` `running→completed`（`sm0227-1-a03`）在同一事务写入 `crm_follow`（`method='demo'`、`outcome='completed'`、`is_valid=true`、`body=conclusion`），以 `demo_id` 唯一约束去重，动作响应新增 `follow_id`；确认/开始/改期/缺席/取消均不生成跟进。
   - `DemosView.vue` 已移除 G24 活动告警并更新提示与列表说明；E2E-31 断言完成场次按 `demo_id` 查询 `crm_follow` **恰好 1 条**且含结论、HTTP 完成响应 `follow_id` 与落库记录 id 一致，缺席与取消场次 `demo_id` 关联跟进数为 **0**。
4. **SEO 巡检系统复检与运营边界（B2-D-20）**：
   - 巡检结束后，本次巡检范围内未再命中的 `open` 问题由系统自动置为 `fixed`（关闭告警）；`ignored` 保持忽略**不自动关闭**；命中已修复/已忽略问题仍重开为 `open` 并累计 `hits`。
   - 人工调用 `sm0122-1-a01` 服务端返回 **422 `01_078_STATE`** 拒绝（前端按钮保持禁用）；运营手工仅可忽略 `a02`、重开 `a03`（fixed→open）与 `a04`（ignored→open，后端兼容 a03）。前端 `seoIssueTransitionActions` 对 `ignored` 改用正式尾码 `sm0122-1-a04`，E2E-26 正向断言手工 a01 422、自动 fixed、ignored 保持与 UI `a04`/`a03` 重开。
5. **客户成员管理企业管理员专属（B2-D-18，`API-01-132/133/134` 与 B2-QA-08 ③）**：
   - 权限规则：`b2Permissions.ts` 将 `portalMember.read`/`update`/`disable` 改为 **exact** 映射 `API-01-132`/`133`/`134`（移除旧 `proxy` 及错误映射的 `API-09-087/088`）。
   - 管理员身份判定：因迁移 `0009` 将 `portal.member_*` 权限点授予 `customer_member` 角色、由服务层 `member_role='admin'`（无显式 admin 时最早生效成员）逐对象二次校验，普通成员的 `me.permissions` 也会包含 132/133/134；故前端**在 `GET /portal/members` 返回 200（服务端已确认调用者为管理员）后才渲染成员表、刷新按钮与编辑/停用按钮**。
   - 普通成员体验：普通成员调 GET/PATCH/disable 分别收到 403 `01_132_FORBIDDEN`/`01_133_FORBIDDEN`/`01_134_FORBIDDEN`（E2E-32 HTTP 实测通过）。UI 普通成员仅显示友好的「当前账号为本企业普通成员（非企业管理员）」说明（`data-test="portal-member-non-admin-note"`），成员表与编辑/停用按钮数均为 **0**，不弹红色故障横幅、不在同次挂载中并发重发；离开再进入组件时按权限实时性重新确认至多 1 次（E2E-32 实测往返 2 次进入共 2 次 GET、无重发风暴，切换企业上下文时重置拒绝记录）。员工身份域仍 403 `01_132_MEMBER_SCOPE`。
   - 停用联动撤权：后端停用成员除撤销会话外，还撤销其在本企业的 `iam_binding` 角色绑定与未用 `iam_invite` 邀请；E2E-32 实测被停用成员会话 `/auth/me` 返回 401 且未撤销 `iam_binding` 计数为 **0**，并保留自停/最后一名管理员 409 `01_134_MEMBER_PROTECTED` 保护。
6. **公开表单沙盒同源适配（保留说明）**：后端公开写要求 `Host` 命中 verified 域名且非空 `Origin`/`Referer` 与 `Host` 同源。本地 Vite dev/preview 代理在收到沙盒 `X-Public-Site-Host` 时改写 `Host`、**移除浏览器本机 `Referer`** 并为写请求设置非空 `Origin: http://<host>`（不会发送空 `Origin:`/`Referer:` 空头，兼容后续 03 对空头的收紧修复）。E2E 脚本 `api(..., { publicHost })` 对写请求同样发送非空 `Origin` 与非空 `Host`。

**仍保持禁用/只读的未开放子项**：栏目物理删除、客户回收站恢复（清 `deleted_at`）、意向产品 `crm_opp_product` 手工写、商机日常转交 `transfer`、标签手工写、`cms_prompt` 新建 POST（仅启停开放）、预览凭据（API-01-014）与素材标签/替换/回收（API-01-068/069）、模块 09 客户自助注册/邀请/审核、续费 API-01-135/136、原单资料列表 API-15-028、模块 14 获客成本统计报表（B6）。

**缺口台账结构（`src/lib/b2Catalog.ts`）**：
- 活动 `CONTRACT_GAPS` 收敛为 **13 项**（无 `部分阻断` 级，不含已修复项）：G01、G05、G06、G07、G09、G10、G11、G12、G13、G14、G15、G16、G19。
- `RESOLVED_GAPS` 扩展为 **11 项**（带 `resolvedIn`，仅在页面清单折叠区作追溯展示）：G02、G03、G04、G08、G17、G20、G21、G22、G23 以及本轮新增 **`G24`（`484013b` B2-D-19）** 与 **`G25`（`484013b` 必修 1）**；原 G20 的 `evidence` 也已更新为 `pending` 不共享、`pool` 才共享的最终口径，避免残留旧证据。
- `UI-01-09` 摘要中「API-01-002 未挂载」旧表述已改为「已在后端挂载并过滤受限 audience；公开检索展示归 Nuxt 前台任务」（对应 B2-QA-08 ②）。

**尚待 03 下一轮后端修复的事项（不在本轮后端 `a1e817d` 内，前端不越权修改）**：
- 05 报告中的 `B2-QA-01`（内置角色默认权限过度授予）、`B2-QA-02`（空 Origin/Referer 绕过）、`B2-QA-03`（报价 A03 审批凭据）、`B2-QA-04`（状态动作 If-Match 缺失 428/412）、`B2-QA-05`（B2 回退脚本误删 B1 `cms_site` 规则）归 03 修复；`B2-QA-07`（`PROJECT.md` D-006 引用了已取消的 CI 运行号）归 03 更正。
- 本轮已做前端侧兼容准备：①E2E `api()` 对 `/staff/actions/...` 在未显式指定 `version` 时自动读取目标最新 `row_version` 写入 `If-Match`（03 开启强制 If-Match 后正向动作不触发 428/412，显式传 `version` 的负向测试不受影响）；前端所有放开动作按钮本身已携带真实行 `row_version` 的 If-Match。②公开调用不传空头。③若 03 按 `B2-QA-01` 收紧 `org_admin`/`site_operator` 默认权限，则下一轮合并后 E2E 需将依赖 CRM/发布权限的测试操作从默认 `admin` 切换为显式授权的测试角色夹具（届时合并 03 新提交后一并适配与复跑）。

#### 12.9.4 强制 If-Match、审批单与角色权限收敛适配（328fef7 / 迁移 0010，TECH §14.8）与测试证据

**1. 强制 If-Match（缺头 428 `VERSION_REQUIRED`、旧版本 412 `STALE_VERSION`）**：
- 前端新增统一状态动作执行器 `ctx.runTransition(ruleId, spec)`（`src/composables/b2Context.ts`），已将全部状态动作弹窗/按钮迁移接入（域名、栏目、页面及页面版本、装修版本、内容/内容版本、表单与原始咨询/人工核实、SEO 规则与问题、营销弹窗、坐席会话、客户五维、联系人关系、复核裁定、撤销协作、跟进计划完成/取消、公海启停、路由规则/成员、销售流程、报价动作、商机阶段推进与暂停/激活/输单等）：
  - 发送时**从当前对象 `row` 取 `row_version`** 作为 `If-Match`（对齐后端各 `transition_*` 服务层按目标行自身 `row_version` 校验 `check_if_match` 的基准）；
  - `send(v)` 首发、`retryTask(nv)` 重提共用同一业务动作闭包（参数即当次 `If-Match` 版本号）；
  - `latestLoader` 使用通用 `GET /staff/records/{resource}/{id}` 单条接口读取最新对象。
- **412 走已有双栏对照（`VersionConflictCard`）**：`runAction` 捕获 `412`/`STALE_VERSION` 时拉取 `latestLoader` 最新对象，生成 `kind='conflict-412'` 对照卡片（`transitionConflictRows` 仅比较服务端行中存在的字段并强制比较 `row_version`），**不自动盲覆盖**；只有用户点击 `确认按服务端最新版本重新提交`（`data-test="conflict-confirm-retry"`）才用服务端最新版本号重新发送，成功后关闭对照卡并回调刷新。已把 `<VersionConflictCard>` 挂载进各动作对话框内部（避免主面板卡片被模态遮罩遮挡；公海行内无弹窗动作在主面板渲染）。
- **428 提示刷新重取**：`runAction` 对 `428`/`VERSION_REQUIRED` 提示「服务端未执行本次变更，缺少有效版本号」并构建 `kind='refresh-428'` 卡片（`data-test="version-refresh-card"` / `version-refresh-retry`），文案引导刷新重取；点击重试时**再次实时调用 `latestLoader` 拉取最新 `row_version`** 后重发动作（不沿用旧缓存版本）。分类与对照纯函数 `versionErrorKind`/`transitionLocalBody`/`transitionConflictRows` 在 `b2Logic.ts` 并配单测，`b2Context.spec.ts` 覆盖 `runTransition` 正常、412 重试、428 实时重拉与掩码禁盲提分支。

**2. 报价 `sm0228-1-a03` 继续禁用（不绕过审批）**：
- 后端 `328fef7` 已强制 `a03` 绑定一次性消费的真实审批单 `wf_instance`（对象、动作、源版本、复核人非申请人且具复核资格，无审批依据返回 **422 `02_078_APPROVAL`**），B2 无审批创建接口（模块 10 B5 顺延）。
- 前端保持 `quote` `pending` 的 `sm0228-1-a03` 禁用按钮不挂载动作规则，禁用提示与 `b2Catalog` G10、顺延台账 `approval-center` 均已改为上述最新理由（不再写「后端未校验 approval_id」）。

**3. 角色权限收敛（迁移 `0010` / B2-QA-01）与前端适配验证（无因权限收紧产生误禁用）**：
- 菜单、路由守卫与 `ActionButton` 继续严格按服务端 `/auth/me` 返回的 `me.permissions` 计算（exact 优先、G09 proxy + 403 锁）。静态比对确认 `b2Permissions.ts` 所有非 proxy 规则的 `(resource, action)` / `api_id` 均在 `B1_PERMISSIONS` 目录内；`portalMember.*` 保持 exact `API-01-132/133/134`。
- `customer.transfer`（`crm_customer:transfer`）弹窗补充说明：服务端强制转移还须显式授予 `crm_sensitive/customer_transfer`（默认角色未授予返回 403），防止把权限收敛误判为通用按钮故障。
- **E2E 夹具适配（与 03 `b2_integration` 模式对齐，全部在 `fixtures` 透明声明）**：由于 `org_admin` 默认移除 `crm_*`/`desk_todo`，`setupCrmActors` 在正式 `admin` 登录前显式为 bootstrap `admin` 追加 `sales_manager` 角色绑定与 `crm_sensitive/customer_transfer` 授权，并以 `org_assignment.manager_id` 建立 `admin → mgr → salesA/salesB` 真实汇报链（`subordinate_employee_ids` 为递归 CTE），随后重新登录 `admin` 使前端 `me.permissions` 为最新授权。另建**未加绑 `sales_manager` 的纯 `org_admin` 对照账号**与 `site_operator` 夹具账号验证收敛本身。客户合并申请测试改由下属 `salesA` 发起、`mgr` 作为非申请人主管审批（审批归属 `applicant_id` ∈ 下属集合）。E2E `api()` 对 `/actions/`、`/opportunities/{id}/stage` 与 `/transfer` 在未显式传版本时自动拉取目标最新 `row_version` 写入 `If-Match`（显式传版本号的负向测试不受影响）。

**4. 可复现路径与共享证据目录**：
- 仓库根目录 `REPO_ROOT` 由 `import.meta.url` 推导（支持 `B2_REPO_ROOT`），`OUT_DIR` 默认仓库相对 `artifacts/b2-admin`（支持 `B2_OUT_DIR`），**已清除全部 `/workspace/...e22167td/...` 与固定 npx 哈希目录硬编码**；`playwright-core`（`B2_PLAYWRIGHT_CORE` → 本地依赖 → `$HOME/.npm/_npx` 扫描 → 全局 `npm root -g`）、Chrome（`B2_CHROME_BIN` 或常见路径自动探测）、`psql`（`B2_PSQL_BIN`/`PGBIN` → `PATH` → 标准路径）均支持环境变量或自动解析。
- 脚本在**每个场景落盘、正常结束及 `process.on('exit')` 时自动同步** `e2e-results.json` 与本轮全部截图到跨沙箱共享目录 **`/home/trae/b2-admin-evidence/`**（默认读取 `/home/trae` 存在即落此路径，可用 `B2_EVIDENCE_DIR` 覆盖；启动时清理共享目录旧 PNG 保证数量与本轮严格一致）。05 无需访问 04 的 `/workspace` 沙箱，直接读取 `/home/trae/b2-admin-evidence/e2e-results.json` 与 `/home/trae/b2-admin-evidence/screenshots/` 即可按 `gitCommit` 核验证据。
- **05 默认命令复跑步骤**：
  1. 启动 PostgreSQL 18 隔离实例并创建迁移/运行账号与干净库（默认 `B2_PG_HOST` 探测 `/tmp/b2pg-sock` 否则 `127.0.0.1`，端口默认 `55433`、库名默认 `hope_b2_ui`，均可用 `B2_PG_*` 环境变量指定），授权运行账号默认 DML 权限。
  2. 同时设置 `MIGRATE_DATABASE_URL` 与 `DATABASE_URL` 执行 `hope-migrate migrate` 与 `hope-migrate check-separation`，再执行 `BOOTSTRAP_ADMIN_PASSWORD='Admin#2026B2' BOOTSTRAP_COMPANY='云枢数智科技有限公司' hope-migrate bootstrap-admin`。
  3. 启动 API：`DATABASE_URL=... API_BIND=127.0.0.1:18082 ./target/debug/hope-api`；在 `apps/admin-web` 启动 Vite：`VITE_API_PROXY_TARGET=http://127.0.0.1:18082 pnpm dev --host 127.0.0.1 --port 15173 --strictPort`（端口不同用 `B2_UI_BASE` 覆盖）。
  4. 在仓库根目录执行 `node apps/admin-web/scripts/e2e-b2.mjs`（库名非 `hope_b2_ui` 时加 `B2_PG_DB=<库名>`，管理员密码非默认值时加 `B2_ADMIN_PASSWORD`），自动产出仓库 `artifacts/b2-admin/` 并同步 `/home/trae/b2-admin-evidence/`。

**5. 本地检查与 E2E 结果（04 自测/联调，非 05 独立验收）**：
- `pnpm -r typecheck` 通过；`pnpm -r test` **18 个测试文件、129 项测试全部通过**，覆盖率 lines/statements **99.21%**、branches **94.01%**、functions **98.91%**（门槛 80% 未下调）；`pnpm -r build` 通过；`cargo fmt --all -- --check`、`python3 scripts/ci/check_docs.py`、需求 SHA256 校验全部通过。
- **最终合并后端 `612e24a`（含 `484013b`、`328fef7`、迁移 `0001~0010`）隔离库联调**：干净 PostgreSQL 18.7 库 `hope_b2_ui_r2`（owner `hope_migrator`、`hope_runtime` 运行，`check-separation` `violations=0`）+ 新编译 `hope-api` + Vite + 真实 Chrome，结果 **33/33 场景通过（passed=33, failed=0），`backendDefectsFound=0`、`backendDefects=[]`**（扩充了 `E2E-33` 权限收敛与强制 If-Match 专项）。
- **E2E-33 实测要点**：
  - 纯 `org_admin`（未加绑 `sales_manager`）：客户/线索/desk 待办 HTTP **403**、`cms-site` **200**；UI 直输 `/crm/customers` 跳 `/403` 且 **0 次**业务请求；`/cms/sites` 正常可用（不误禁用）。
  - 显式授权 `admin` CRM 可用；`sales_manager` 可读下属客户 200、不可见非下属外部私海客户（详情 **403**、列表不含）；未授予 `crm_sensitive` 的 `mgr` 强制转移 **403**，显式授予的 `admin` 强制转移 **200** 并可转回。
  - `site_operator` 无站点会话：`cms-page` 列表 200 空集（零泄露）且单条详情 **403**、原始留资 **403**；绑定当前站点（`X-Site-ID` 登录会话）：本站页面列表 **200** 且 UI `/cms/pages` 正常渲染（不误禁用），原始留资与发布列表/创建 **403**，`me.permissions` 不含 `API-01-022/094`，直输 `/cms/releases` 跳 `/403` 且 **0** 发布请求。
  - 强制 If-Match：无 `If-Match` 头返回 **428 `VERSION_REQUIRED`** 且未变更；旧版本 `999999` 返回 **412 `STALE_VERSION`**；真实外部推进栏目 `row_version` 后 UI 旧版本提交触发 **412 弹窗内双栏对照卡片**（未盲写），点击「确认按服务端最新版本重新提交」后栏目真实停用 `enabled=false`。
- 注意：`docs/QUALITY.md` 为 05 专属报告，04 未改动（05 首轮「不通过」结论完整保留）；`PROGRESS.md` 04 行保持「待验收」，05 首轮其他后台以外阻断（如 `b2/web` 公开页与续费契约 `B2-QA-07` 等）及 `B2-QA-01~05` 后端复验是否通过，以 05 合并最终分支后的独立复验结论为准。回退脚本空库演练由 03 `4868288`（`B2-QA-05`）承担，05 未复验前不宣称已放行。

## 13 B2 联调补充：公开接口安全加固、访客运行时与 G02/G04/G05 决策（分支 `b2/backend`）

> 背景：04 在 `b2/web`（提交 `c5ffd70`，CI `51620823044`）联调全新隔离库实测：`API-01-003/004` 未校验 Host/Origin，维护态仍可写入；`API-01-002/006/007/008/024/025/026~028` 404；另有 G02/G04/G05 粒度差异。本轮仅改后端（不动 `apps/web` 与 `apps/admin-web`），由 04 收口适配。

### 13.1 必修安全修复（B2 内，已落地）

- **服务端同源与来源校验**：新增 `crates/crm/src/public.rs::verify_public_request`，所有公开接口统一执行：
  - `Host` 必须是目标站点在 `cms_domain` 中 `verify_state='verified'` 且 `released_at IS NULL` 的域名（去端口/小写归一化）；
  - 写请求（表单提交、访客会话、咨询会话/消息、访客附件申请/完成）**必须携带 `Origin` 或 `Referer`**，其 scheme 仅 http/https、含 host/port 与 `Host` 完全同源且是绑定域名；无 Origin/Referer 直连、他站 Origin、伪造 Origin、伪造 Referer、他站 Host 全部 `403 ORIGIN_FORBIDDEN`；`Origin: null` 拒绝；
  - 读请求（表单读取、搜索、消息拉取、会话版本、附件结果、跳转）必须 `Host` 命中绑定域名；若带 Origin/Referer 也做同源校验；
  - 站点运行态：公开写要求 `cms_site.status='active'` 且 `published_id IS NOT NULL`（维护 `maintenance`、停用/草稿/回收、未发布一律 `409 SITE_UNAVAILABLE`）；`submit_form` 事务内再次核对表单归属站点、运行态与联系方式，双重防 TOCTOU/跨站插入；
  - 原 `site_active()` 误放行 `maintenance` 已修正为仅 `active` 且已发布。
- **部署要求（强制）**：`hope-api` **不得直接暴露公网**。生产必须由统一入口（NGINX/网关/BFF）对外提供同源站点，仅允许内网/回环访问后端；入口必须保留原始 `Host` 与 `Origin`/`Referer`（禁止改写为内部主机名或清空来源头），并在网关层拒绝未知 Host；`/api/v1/internal/site/render` 仅限受信任站点渲染服务内网调用。即使网关被绕过，后端仍按上述规则拒绝跨站/伪造来源/无来源写入。
- **负向集成测试**（`it_01_public_origin_and_runtime_guard`）：他站 Origin、他站 Host+Origin 提交本站表单、伪造 Origin、无 Origin/Referer 直连、伪造 Referer、未绑定 Host、维护态提交、未发布站点提交均被拒，且每步断言 `cms_submission` 与 `crm_lead` 零落库；仅同源合法请求（Origin 或 Referer）可落库一次；公开表单跨站 Host 读取不泄露。

### 13.2 公开能力补齐（B2 页面能力）

- **API-01-002 站内搜索** `GET /api/v1/public/search`（Host 判站、仅当前生效 `cms_release` + `cms_release_item` 中未撤销未过期且公开 `audience=public` 页面；关键词转义 ILIKE 标题/正文，`kind` 过滤，`limit 1..=100` 默认 20，`o:<offset>` 游标；空/超长关键词 `422 01_002_KEYWORD`；返回 `data.items[{title,path,excerpt}]` 与顶层 `page{has_more,next_cursor}`）。
- **API-01-025 创建访客会话** `POST /api/v1/public/visitor-sessions`（迁移 0006 `cms_visitor_session`，仅存 `token_hash`/`visitor_key`/站点/有效期 24h；下发 `hope_visitor` Cookie `HttpOnly; Secure; SameSite=Lax; Path=/`，Cookie 令牌不落库；同幂等键重放返回同会话并轮换令牌，不新增会话）。
- **API-01-006/007/008/029 公开咨询会话与消息**：`POST /public/chats`（需有效本站访客 Cookie + 站点 `portal_policy.chat_enabled != false`，建 `cms_chat(channel=human,state=open)` 返回 `chat_id/mode`）；`POST /public/chats/{id}/messages`（校验访客归属，`human=true` 触发 `open→routing` 人工接管，闭合会话 `409 01_007_CLOSED`，行锁串行取 `seq`，幂等重放不重复落库）；`GET /public/chats/{id}/messages`（`after_seq`/游标分页，仅 `visitor/employee/system` 可见消息，`internal` 备注不返回，越权 `422 01_008_CHAT_SCOPE`）；`GET /public/chats/{id}`（`01_029_SESSION`）。
- **API-01-024 人工客服双向会话（如实降级）**：`GET /public/chats/{id}/socket` 经访客鉴权后返回 `426 Upgrade Required` 与 `code=01_024_REST_POLLING`，提示使用 API-01-008 REST 轮询；**不升级 101、不伪造成功**；WebSocket 实时推送登记为降级项（见 §13.5）。
- **API-01-026~028 访客附件**（迁移 0006 扩展 `sys_upload`：`owner_id` 可空 + `site_id/visitor_key/form_id/chat_id/digest`，约束匿名上传必须绑定站点/访客且表单与对话二选一；复用 `sys_file/sys_file_blob` 最小受控体系）：
  - `POST /public/uploads`：仅表单（本站启用表单）或公开对话（原访客）二选一；默认允许 `png/jpeg/text/plain/pdf` 且 ≤2MB（可由 `cms_site.portal_policy.upload_mimes/upload_max_bytes` 收窄），拒绝 `422 01_026_FILE`；返回 `{id,url,expires_at}`（15 分钟）。
  - `POST /public/uploads/{id}/complete`：仅原访客/本站/未过期；校验 `If-Match` 版本、字节数、SHA-256 摘要；A 版最小流式上传需随 `digest` 附带 `content_base64`（生产替换对象存储直传）；成功后创建 `sys_file(owner_id=NULL, security_class=private, status=ready)` 并绑定 `sys_upload.file_id`；失败 `422 01_027_FILE`。
  - `GET /public/uploads/{id}/result`：仅原访客可查 `{ready,file_id?}`；未核验/越权/失效 `422 01_028_FILE`；匿名附件不提供任何按编号公开读取地址（受控下载仍走员工鉴权路径）。
- **G05 301/302 执行**（补充 `GET /api/v1/public/redirects?path=`，Host 判站；读取启用 `cms_seo_rule` 的 `redirect/jump` 规则，仅允许 301/302、外链/站内链、最多 5 跳并阻断循环，返回 `Location`；非法码 `422 01_REDIRECT_CODE`，循环 `422 01_REDIRECT_LOOP`）。
- **迁移与回退**：`migrations/20261224000600_b2_public_runtime.sql`（访客会话表 + `sys_upload` 匿名列/约束/索引），回退 `scripts/db/b2_public_runtime_rollback.sql`；回退顺序更新为 0006 → 0005 → 0004 → B1 0003/0002，`it_15_04` 已演练并断言表移除与恢复。
- **新增权限目录点**：API-01-002/006/007/008/024/025/026/027/028/029（公开接口按来源与访客令牌鉴权，不依赖员工 RBAC；目录点供联调/前端权限说明）。

### 13.3 G02/G04/G05 差异处理决定（决策记录）

| 编号 | 差异 | 决定与依据 | 前端降级/适配 |
|---|---|---|---|
| G02-01 | `render_page` 字段少（blocks 为 `component`、seo 为 `title/description/indexable`） | **已对齐正式契约**：`API-01-001` 输出每块 `{code,revision,props}`；`seo` 固定返回 `{description(≤500), canonical(≤2048，兼容 canonical_url), robots(≤80，缺省按 indexable 推导 index,follow/noindex,nofollow)}`；`title≤200` | 04 可改为直接读取正式字段，原兼容降级可移除或保留兜底 |
| G04-01 | 错误码合并/字段校验码不统一 | **按语义拆分公开错误码**：来源/同源 `403 ORIGIN_FORBIDDEN`、站点运行态 `409 SITE_UNAVAILABLE`；表单关闭 `409 01_003_FORM`、版本 `409 01_004_REVISION`、风控 `422 01_004_CHALLENGE`；字段级校验保持 `422 INVALID_FIELD`（正式契约未定义字段码，不把必填/格式错误合并成业务码）；搜索 `422 01_002_KEYWORD`；附件 `422 01_026/027/028_FILE`；跳转 `01_REDIRECT_LOOP/CODE` | 04 BFF 按 HTTP 状态 + code 分支；字段错误读取 `data.field` |
| G05-01 | 表单版本换 id（新版本生成新 `cms_form.id`，启用新版停用旧版） | **保持数据库详细设计**（`cms_form` 以 id 标识版本、唯一 `(site_id,code,revision)`）；公开读取始终用当前启用版本 id，旧 id 返回 `409 01_003_FORM`；不改为按 code 解析以免旁路发布版本约束 | 04 从发布快照/后台获取当前启用表单 id；旧 id 409 时重新拉取表单配置（前端已诚实降级） |
| G05-02 | 无 301/302 执行接口 | **已补最小公开跳转执行** `GET /api/v1/public/redirects?path=`（见 §13.2）；因正式 API 清单未列该路径，登记为 B2 补充接口 | 04 可接入该路径；未接入前保持静态跳转降级 |
| G05-03 | `API-01-024` WebSocket 成本高 | **降级为 REST 轮询契约**：`426 01_024_REST_POLLING` + API-01-008；不返回 101 虚假成功；WebSocket 列后续批次（需连接管理/广播基础设施批准） | 04 BFF 已降级为轮询，可直接保留并依据 426 明确提示 |
| G05-04 | 访客附件直传（正式为限时直传地址 + 仅 digest 完成） | A 版最小：`complete` 同时接受 `digest` 与可选 `content_base64`（缺失按 `422 01_027_FILE` 拒绝，不伪造成功）；对象存储真实直传后续替换 | 04 按最小契约附带 `content_base64`；待对象存储落地后切换直传 |

### 13.4 测试与验证更新

- 单元新增 `hope-crm::public` 同源/主机归一化用例；Rust 单元合计 23 项。
- 集成：`b2_integration` 新增 `it_01_public_origin_and_runtime_guard`、`it_01_public_search_chat_upload_redirect`，合计 10 项；`b1_integration` 8 项（含 0006 回退演练）全部通过；Rust 集成合计 18 项、单元+集成 41 项，真实 PostgreSQL 18 隔离库全绿。
- 前端未改动（遵守本轮不触碰 `apps/web` 与 `apps/admin-web`）。

### 13.5 仍未补项与原因

- `API-01-024` WebSocket 实时双向推送：按本轮口径降级为 REST 轮询（`426 01_024_REST_POLLING`），需后续批准连接/广播基础设施后实施。
- `API-01-005 登记访问事件`、`API-01-009~023` 等其余公开接口本轮未在清单内，仍为后续批次；`cms_visit_event` 表已建。
- 人工客服坐席端接入/回复/结束（模块 01 后台会话、SM0123-1 人工接入）与 AI 客服（B5）未在本批，公开会话当前 `mode=human/state=open→routing`，后台坐席能力顺延（P2 补充已落地 API-01-080/081/082/131/140，见 §14.3）；AI 客服仍属 B5，不宣称 AI 可用。
- 访客附件病毒扫描/隔离队列与对象存储直传、限时直传 URL 签名：A 版以 `sys_file_blob` 受控存储替代，生产替换与扫描队列登记部署前/后续批次。
- 公开接口按来源细粒度限频（除表单 `guard` 外）未建分布式限流；当前依赖同源校验、表单 guard 与网关限流，登记部署要求。

## 14 B2 后台联调缺陷修复、归属与掩码修复及页面必需写接口（分支 `b2/backend`）

> 背景：04 在 `b2/admin`（提交 `7be4de0`，CI `51626729484`）完成 27 页 + 13 页后台并在隔离库联调，发现 P0 幂等回放泄露/越权、P1 归属与字段掩码缺口及 P2 页面写接口缺口。本轮全部在后端修复并补测试，**不改动前端**（前端按钮由 04 统一放开并复跑 `e2e-b2.mjs`，要求 `backendDefectsFound=0`）。

### 14.1 P0 修复

- **`BE-B2-IDEM-REPLAY-01` 幂等快照与首响应同形**
  - 迁移 `20261224000700_b2_idem_snapshot.sql`：`sys_request` 增加 `response_snapshot jsonb`；回退 `scripts/db/b2_idem_snapshot_rollback.sql`。
  - `crates/db/src/idempotency.rs`：`Claim::Replay` 返回 `response_snapshot`；`complete(Completion)` 在同一业务事务内写入 `status='done'`、对象标识与首响应快照。
  - `apps/api/src/handlers/mod.rs`：新增 `finish_write_snapshot(state, tx, principal, action, headers, (object_type, object_id), Some(&data))`，`data` 与最终返回客户端的 `data` 为同一对象；旧 `finish_write` 仅保留给认证令牌/上下文轮换等自定义重放语义。
  - `crates/db/src/replay.rs::load_replay`：优先返回首响应快照（仅做凭据键兜底剔除），**不再回放整行 JSON、不再附加 `replayed:true`**；无快照的认证类旧凭据回落对象安全视图。
  - 覆盖范围：`b2.rs` 全部 46 处、`b2_ops.rs` 全部 33 处、`public.rs` 4 处（会话/消息/访客上传，访客会话仍自定义轮换令牌重放）、`iam.rs/settings.rs/sites.rs/auth.rs` 普通写处理器（`verify_mfa`、`exchange_site_code`、`switch_context` 保持不落会话凭据的自定义重放）。历史 B1 普通写接口回放也改为与首响应同形（如员工创建回放不再返回整行 phone/email）。
  - 测试：`it_b2_p0_idem_replay_snapshot_and_confirm_authz` 断言报价确认首响应仅 `{confirmed_at, delivery_id, row_version}`、重放 `data` 与首响应完全相等且无 `discount/seller_id/customer_id/terms/subtotal/total`、无 `replayed`；线索/媒体登记重放同形；`b1_integration` 两处旧整行回放断言更新为首响应同形且不含 phone/email。
- **`BE-B2-CONFIRM-AUTHZ-01` 报价确认越权**
  - `crates/crm/src/crm.rs::confirm_quote`：先校验客户归属 `quote.customer_id == principal.customer_id`，再按 `delivery_id`（或该成员最新未撤销投递）校验 `quote_id + member_id + revoked_at IS NULL`，无有效投递一律 `409 02_021_STALE_QUOTE`；通过后才判断 `confirmed` 重复确认返回（响应补 `delivery_id`），`active` 确认增加投递过期校验。非接收人（同企业其他成员或他客户成员）对已确认报价调用返回 409 且不携带 `confirmed_at`。
  - 测试：`it_b2_p0_idem_replay_snapshot_and_confirm_authz` 覆盖接收人确认、同企业非接收人、他客户成员三种越权负向场景。

### 14.2 P1 归属与字段掩码修复

- **`G13/G20/G21` 数据范围与归属**
  - `crates/core/src/authz.rs`：`TargetObject` 新增 `shared`；`self_and_collab` 对 `shared` 对象仅在 `read/list` 动作命中，配置写操作仍要求 `all_authorized`（主管/管理员）。
  - `crates/iam/src/service.rs::load_target`：
    - `crm_pool`、`crm_pipeline`、`crm_stage`、`crm_route_rule`、`crm_route_member`、`crm_tag` 标记 `shared=true`，销售可读/列表（G21）；
    - `crm_lead`（`owner_id IS NULL` 且 `assignment IN ('pending','pool')`）与 `crm_customer`（`owner_id IS NULL` 且 `ownership='pool'`）标记 `shared=true`，公海/待分配记录对销售列表可见（G20）；写操作仍需负责人/协作/主管权限；
    - `crm_review` 按 `COALESCE(applicant_id, 客户/线索负责人)` 设归属与来源/目标负责人及客户协作人，申请人可读/撤回，主管 `all_authorized` 裁定（G13）；
    - 补齐 `crm_inquiry`、`crm_conversion`、`crm_demo`、`crm_demo_participant`、`crm_quote_delivery`、`crm_opp_contact`、`crm_opp_product`、`crm_stage_event` 的归属/协作人。
  - `crates/crm/src/crm.rs::transition_review`：申请人不得裁定本人申请（`403`）；撤回仅申请人（或拥有全授权且非申请人的主管可裁定），避免自批越权。
- **`P1-4` 字段默认掩码**
  - `crates/core/src/authz.rs`：`FIELD_SENSITIVE_EXACT` 增 `landline`、后缀增 `_landline`，掩码按电话处理；新增 `apply_contact_method_modes` 对 `crm_contact_method` 行 `value` 按 `value` / `methods.value` / `methods` 字段策略处理（默认按 `kind` 掩码邮箱/电话，`hidden` 移除，`full` 才明文）。
  - `load_records`/`get_record`（`crates/iam/src/service.rs`）与旧版 `replay.rs` 对 `crm_contact_method` 应用该策略；`crm_lead.landline` 由通用字段策略默认掩码。测试：`authz` 单测 + `it_b2_p1_scope_and_field_mask` 断言列表/详情掩码。

### 14.3 P2 页面必需写接口（已落地，路径与返回 DTO 稳定）

- **模块 01 官网管理**
  - 域名：`PATCH /api/v1/staff/records/cms-domain/{id}`（`primary_flag` 仅 `verified` 可切换主域并原子清除同站旧主域、`redirect_main`、`certificate_ref`）；`POST /api/v1/staff/actions/cms-domain/{id}/{action}`：`sm0102-1-a04`（failed→pending 复验）、`a05/a06/a07`（verified/pending/failed→released 解绑并顺位提升已核验主域）、`a08`（verified 设/切主域）。`create_domain` 已修正：新建未核验域名不再直接成为主域或取消既有主域。
  - 栏目：`POST /api/v1/staff/sites/{id}/directories`（API-01-015）、`PATCH /api/v1/staff/records/cms-directory/{id}`（改标题/上级/排序/终端/目标页 + If-Match）、`POST /api/v1/staff/actions/cms-directory/{id}/{action}`（`sm0107-1-a01/a02` 停用/启用）。
  - 页面：`POST /api/v1/staff/actions/cms-page/{id}/{action}`（`sm0103-1-a01` draft→live、`a02` offline→live 需站点已发布批次；`a03` live→offline 且首页需替代首页齐备；`a04/a05` →recycled；`a06` recycled→draft 路径可用校验）。
  - 素材：`POST /api/v1/staff/media`（API-01-017，校验文件归属、唯一登记 `cms_media`）。
  - 活动费用与 SEO：`POST /api/v1/staff/sites/{id}/campaigns`（API-01-019，返回 `campaign_id/url`）；`POST /api/v1/staff/campaigns/{id}/costs`（API-01-020，十进制文本金额校验、`cost_no` 全局去重）；`POST /api/v1/staff/definitions/cms-seo-rule`（API-01-033，redirect 仅 301/302 且阻断循环）；`POST /api/v1/staff/actions/cms-seo-rule/{id}/{action}`（`sm0121-1-a01/a02`）；`POST /api/v1/staff/sites/{id}/seo-scans`（API-01-021，202 受理且同步轻量巡检当前发布快照并登记 `cms_seo_scan`（迁移 `20261224000800_b2_ops_jobs.sql`，回退 `scripts/db/b2_ops_jobs_rollback.sql`）；返回 `job_id`）；`GET /api/v1/staff/jobs/{job_id}/progress`（按站点逐对象鉴权重读进度）；`POST /api/v1/staff/actions/cms-seo-issue/{id}/{action}`（`sm0122-1-a01/a02/a03` 修复/忽略/重开）；`POST /api/v1/staff/actions/cms-prompt/{id}/{action}`（`sm0118-1-a01/a02` 弹窗启停）。
  - 坐席台：`POST /api/v1/staff/actions/cms-chat/{id}/{action}`（`sm0123-1-a01` open→routing 指定 receiver、`a02` routing→human 独占接入（已被他人承接 `409 01_081_GUARD`）、`a03/a04/a05` →closed）；`POST /api/v1/staff/chats/{id}/replies`（API-01-131，仅本人承接的 human 会话可回复，行锁递增 `seq`，`If-Match` 校验，返回 `{id,seq,sent_at,row_version}`）；`GET /api/v1/staff/chats/{id}/transcript`（API-01-140，过滤 `internal`，按 `seq` 稳定排序与 `o:` 游标分页，本人或授权质检可读）。
- **模块 02 CRM / 客户中心**
  - 客户五维流转：`POST /api/v1/staff/actions/crm-customer/{id}/{action}` 支持 SM0202-1（a03/a04/a07/a08/a09 生命周期，恢复需 `evidence_ids`）、SM0202-2（a01 pool→private 校验负责人有效、a02 private→pool 校验无有效保护期）、SM0202-3（a01/a02/a03 合作）、SM0202-4（a01/a04/a07/a10 风险），返回 `{id,state,row_version,action_code,history_id}` 并带维度字段（lifecycle/ownership/cooperation/risk）。
  - 合并申请：`POST /api/v1/staff/customers/{id}/merge-requests`（API-02-010，登记 `crm_review kind=merge`，审批前不迁移）；复核裁定 `approved` 时同事务执行 `execute_customer_merge`（联系人关系/标签/协作迁移、商机/报价/意向/跟进/演示/保护/咨询/转化/复核转主档、重复档写 `merged_to`）。
  - 联系方式变更/离职/撤权：`PATCH /api/v1/staff/records/crm-contact/{id}`（API-02-032，支持 `name/preferred/methods` 全量替换联系渠道）；`POST /api/v1/staff/actions/crm-customer-contact/{id}/{action}`（SM0205-1 `a01` unknown→employed、`a02/a03` →left 并取消主联系人，`left_on` 可传）；`POST /api/v1/staff/actions/crm-collaborator/{id}/{action}`（SM0217-1 `a04/a05` 撤销协作）；客户中心成员 `GET /api/v1/portal/members`（API-01-132）、`PATCH /api/v1/portal/members/{id}`（API-01-133）、`POST /api/v1/portal/members/{id}/disable`（API-01-134，禁自停/最后一名有效成员，写 `disabled` 并撤销该成员会话）。
  - 分配规则与流程配置：`POST /api/v1/staff/routing-rules`（API-02-004，返回 `rule_id`，含成员权重校验，初态停用）；`POST /api/v1/staff/definitions/crm-route-member`（API-02-027，排除离职/停用/不接收线索）；`POST /api/v1/staff/definitions/crm-pipeline`（API-02-028）；`POST /api/v1/staff/definitions/crm-stage`（API-02-029，概率 0..1、won=1/lost=0）；动作 `crm-route-rule` `sm0212-1-a01/a02`、`crm-route-member` `sm0213-1-a01/a02`、`crm-pipeline` `sm0221-1-a01/a02`。
  - 产品演示：`POST /api/v1/staff/demos`（API-02-017，校验商机/产品/演示人/参与联系人与演示人排期冲突 `409 02_017_CONFLICT`）；`POST /api/v1/staff/demos/{id}/reschedule`（API-02-024，原场次置 `moved` 并新建 `prior_id` 链新场次、复制参与人）；`POST /api/v1/staff/actions/crm-demo/{id}/{action}`（SM0227-1 `a01` 确认、`a02` 开始、`a03` 完成、`a04` 缺席、`a05/a06` 取消）。
- **权限与幂等**：新写接口全部沿用 `start_write` / `finish_write_snapshot`（幂等快照同形）、`authorize_existing`/`authorize_target` 逐对象鉴权与 `hope_iam::write_audit`（`history_id` 为审计事件 id）；配置类新建（路由规则/成员/流程/阶段）要求 `all_authorized`（销售主管/管理员）。
- **迁移与回退**：新增 0007（幂等快照列）、0008（`cms_seo_scan`）与 0009（客户成员管理员 `member_role` 与 portal 成员权限点）；回退顺序更新为 0009 → 0008 → 0007 → 0006 → 0005 → 0004 → B1 0003/0002，`it_15_04` 已演练并断言 `member_role`、`cms_seo_scan` 与 `response_snapshot` 移除。

### 14.4 测试与验证（真实 PostgreSQL 18 隔离库）

- 新增集成测试 5 项：`it_b2_p0_idem_replay_snapshot_and_confirm_authz`、`it_b2_p1_scope_and_field_mask`、`it_b2_p2_cms_ops`、`it_b2_p2_crm_ops`、`it_b2_p3_search_audience_and_missing_contact_submission`；新增 `hope-core` 字段掩码断言（`landline`、`crm_contact_method.value` 默认/`hidden`/`full`）。
- 本地全量：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace --all-features` 全绿；Rust 单元 23 项、集成 23 项（`b1_integration` 8 + `b2_integration` 15），合计 46 项。
- 前端未改动；`apps/admin-web` 与 `apps/web` 无本提交变更。

### 14.5 仍无法在本批完成项（顺延清单，前端不得伪造）

| 项目 | 原因 | 顺延批次 |
|---|---|---|
| 定时发布 Worker / 定时发布调度 | 需独立调度 Worker 与发布队列、时钟/失败重试/取消语义联调；本批仅即时发布与 `cms_release.pending` 占位 | B3/B4 独立调度批次 |
| PDF / Excel 导出 | 需服务端文档渲染与模板/字体/分页稳定输出，且依赖模块 15 导出批次与队列（当前仅 CSV 受控导出） | B6（模块 15 完整导出批次） |
| 对象存储真实直传（预签名/分片） | 依赖 OpenDAL OSS/内网对象存储适配与部署凭据，本批为最小受控上传/下载 | 部署准备批次（B6/上线前） |
| 团队待办 SSE / 实时推送 | 需模块 13 团队待办范围与推送通道（含访客 WebSocket 连接管理），本批仅个人待办与 REST 轮询降级 | B6（模块 13 完整待办） |
| 审批中心（模块 10，B5） | 审批创建/决定/模板中心属模块 10 全量，B2 仅最小复核单与审批凭据校验夹具 | B5 |
| AI 客服 / AI 销售助手 / 知识检索（模块 12，B5） | 模型接入、知识库权限检索与降级策略属模块 12 全量；本批不接入外部模型，保留人工入口 | B5 |
| 客户中心在线续费（API-01-135/136） | 依赖模块 03 合同/续费与模块 07 许可权益 | B3/B4 |
| 客户注册/邀请/审核与 OIDC/短信 | 属模块 09 客户侧全流程与外部认证渠道 | B5/B6 |

> 其余差异：`API-01-005` 访问事件、`API-01-014` 预览凭据、`cms-component/cms-template/cms-model` 写接口、素材标签/替换/回收恢复、`crm_opp_product` 手工写与商机日常转交、客户回收站恢复等仍按 §12.7 顺延，前端保持禁用说明；本轮按 04 列出的页面必需写接口优先补齐，不扩大模块 07/10/12/14 全量。

### 14.6 追加两项修复与口径判定（2026-12-25，前台 `b2/web` `18de639` 联调反馈）

| 编号 | 事项 | 判定与实现 | 证据/影响 |
|---|---|---|---|
| B2-D-14 | 匿名搜索泄露受限页（`/partner-only`） | `create_release` 计算生效受众并写入 `cms_release_item.payload.audience`：`cms_page.audience` 非 `public` 优先取页面受众，否则取区块 `props.audience` 中首个非 `public` 值，缺省 `public`；`public_search` 三重过滤：`payload.audience`、`cms_page.audience` 与区块 `props.audience`，并兼容历史发布数据（payload 无顶层 audience 时仍按页面/区块受众排除）。不动 `apps/web`（`b2/web` 已按区块 `props.audience` 做 SSR 拦截与 noindex） | `it_b2_p3_search_audience_and_missing_contact_submission`：区块受限页、页面主档受限页均不命中匿名搜索；剥离顶层 audience 的历史数据仍不命中；公开页正常命中 |
| B2-D-15 | `submit_form` 缺联系方式是 422 还是留存 failed（S18-N02） | **以正式需求为准**：01 正式需求 §1.7「提交时先校验字段、验证码及访问频率。通过校验后独立保存原始记录……创建失败：保留待处理记录，支持重新处理」、§2.3/§2.4「缺少有效联系方式的原始咨询可留存，不直接建立普通销售线索」及 SRS §1.7/§2.3 同文。实现：撤销 `edc55a9` 在入库前的 missing-contact 422 拦截；`route_crm=true` 缺有效 phone/email 时先保存 `cms_submission`，`route_submission_to_crm` 返回 `422 02_002_CONTACT 缺少有效联系方式` 被捕获并落 `process_state='failed'`（`error_text` 记录原因），不创建 `crm_lead`/`crm_inquiry`，向访客返回 **200 受理回执**（不泄露内部原因），可由 `sm0119-1-a03` 重试且保持 failed。`S18-N02` 场景描述更新为「200 受理 + 原始记录 failed 留存 + 不建线索」；04 复跑前台脚本时按此口径断言（前端已能处理真实 200 回执，无需改 `apps/web`） | `it_b2_p3_search_audience_and_missing_contact_submission`：缺联系方式提交 200 受理、`cms_submission.process_state=failed`、`crm_lead=0`/`crm_inquiry=0`、重试保持 failed 且仅一条原始记录 |
| B2-D-16 | 前台 `b2/web` `18de639` 6 项适配 | 前台已按后端契约完成 6 项适配（53/53 通过）；后台按钮由 04 在 `b2/admin` 放开并复跑 `e2e-b2.mjs`；本轮不改 `apps/web` | 汇报注明；后端写接口清单见 §14.3 |

> 追加修复提交见 `docs/PROGRESS.md` B2 行；本轮最终测试口径：Rust 单元 23 + 集成 23（b1 8 + b2 15）= 46 项全绿。

### 14.7 04 后台终验留项处理（五项结论，2026-12-25，实现提交 `484013b`）

| 序号 | 事项 | 结论与处理 | 依据 / 证据 |
|---|---|---|---|
| 1 | `cms-domain`、`cms-directory`、`crm-contact/{id}` 单条 GET 被 PATCH 静态路由遮蔽返回 405 | **改代码**：`records.rs` 增加 `get_cms_domain/get_cms_directory/get_crm_contact` 包装器，三条路由改为 `get(...).patch(...)`；复用统一 `get_record_impl` 做逐对象鉴权（`load_target`+`authorize`）与字段投影/掩码（`crm_contact_method.value`、`landline` 的策略保持不变） | 测试断言三条 GET 均 200 且返回详情；`cms-domain` 用销售 token 访问返回 403（逐对象鉴权） |
| 2 | `/portal/members` 缺权限码，普通成员可编辑/停用，与「客户管理员专属」不符 | **改代码**：迁移 0009 为 `iam_member` 增加 `member_role`（admin/member，存量企业以最早生效成员回填 admin），补齐存量成员 `customer_member` 角色绑定，并补充 `portal.member_list/member_update/member_disable` 权限规则；权限目录登记 `api.01.132/133/134`。接口先验身份域（员工/非客户返回 `403 01_132/133/134_MEMBER_SCOPE`，保留 04 E2E-32 断言）与 RBAC 权限点 `portal.member_list/update/disable`，服务层再逐对象校验当前成员为企业管理员（存在显式 `admin` 时仅显式管理员；否则最早生效成员为管理员，兼容未标注的夹具/存量），普通成员返回 `403 01_132/133/134_FORBIDDEN`。保留自停 409 `01_134_MEMBER_PROTECTED`、最后一名管理员 409 `01_134_MEMBER_PROTECTED`；停用同时撤销该成员在本企业会话、角色绑定与未用邀请码 | 迁移 `20261224000900_b2_portal_member_admin.sql` + 回退 `scripts/db/b2_portal_member_admin_rollback.sql`（回退顺序 0009→0008→…，`it_15_04` 演练）；测试断言普通成员 GET/PATCH/disable 均 403、管理员可查改停、自停 409、绑定撤销且被停用会话 401 |
| 3 | 演示完成后不自动生成 `crm_follow` | **改代码**（SM0227-1-A03 办理结果明确「生成跟进」，一致性「改期撤旧提醒」、联动「仅完成计次数」）：`crm_demo` `running→completed` 时在同一事务写 `crm_follow`（`method='demo'`、`outcome='completed'`、`feedback`/`body` 取完成结论、`actual_attempt=true`、`is_valid=true`、`demo_id=当前演示`），以 `uq_crm_follow_01(demo_id)` 去重，重复不重复生成；响应增加 `follow_id` | 测试断言完成演示生成且仅生成 1 条 `crm_follow`（含 `demo_id` 关联与结论内容），确认/开始/缺席/取消不生成 |
| 4 | SEO 扫描只累计/重开命中项，不把消失问题置 `fixed` | **改代码**（SM0122-1-A01：系统/问题消失时 open→fixed，办理结果「关闭告警」；一致性「同路径同问题归并」，异常「复检超时保持待处理」）：巡检结束后，将本次巡检范围内未再命中的 `open` 问题自动置 `fixed`（指定 `paths` 时仅处理这些路径，未指定则全站）；`ignored` 保持忽略不自动关闭；命中 `fixed/ignored` 仍重开为 `open` 并累计 `hits`；运营手工仅可 A02 忽略与 A03(fixed)/A04(ignored) 重开（兼容既有 a03 重开入口），**禁止人工 A01 标修复**（返回 422） | 测试断言未消失 open 问题自动 fixed、ignored 不自动关闭、人工 a01 被拒、a02/a03 忽略与重开正常 |
| 5 | 未分配 `pending` 线索被 `load_target` 标为 shared，销售可见 | **改代码**（01 正式需求 §2.1「待分配线索」为独立入口、§2.3「待分配及公海线索可无负责人」、§2.5「未命中规则或无可接收人员时转待分配并通知主管，允许人工重新分配」、§2.10 公海规则仅约束公海池；SM0201-2-A01/A03「分配领取/入池」）：`pending` 是主管分配队列、**不是公海**，取消其 shared；仅 `assignment='pool'` 且无负责人的公海线索对 `self_and_collab` 销售只读/列表共享（默认字段脱敏），写操作仍需负责人/协作/主管；`pending` 仅 `all_authorized`（主管/管理员）可见与分配。`crm_customer` 仅 `ownership='pool'` 保持共享 | 测试断言 pending 线索销售列表不可见、详情 403，主管可见；入池为 `pool` 后销售列表可见且详情 200（手机/固话默认掩码） |

> 前台 `b2/web` `18de639` 6 项适配已通过（53/53），本轮未改动 `apps/web` 与 `apps/admin-web`。本轮测试口径不变：Rust 单元 23 + 集成 23（`b1_integration` 8 + `b2_integration` 15）= 46 项，全部通过；本地 `cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace --all-features` 全绿。

### 14.8 05 独立验收六项阻断修复（B2-QA-01~06，2026-12-25，实现提交 `328fef7`）

> 05 验收结论为不通过（6 项阻断 + 文档低项），本轮修复前五项并更正文档；04 的 QA-06（前端适配 If-Match 等）由 04 自行对齐，本轮未改动 `apps/web` 与 `apps/admin-web`。

| 编号 | 阻断 | 修复与判定 | 证据 |
|---|---|---|---|
| B2-QA-01 | 内置角色过度授权（org_admin 全 crm_*；site_operator cms_release/cms_submission 等无站点范围；sales_manager 全企业） | **新增迁移 `20261224001000_b2_role_least_privilege.sql`**（回退 `scripts/db/b2_role_least_privilege_rollback.sql`，回退顺序 0010→0009→…→0004→B1 0003/0002）：<br>① `org_admin` 删除全部 `crm_*` 与 `desk_todo` 默认规则（保留 B1 组织/账号/角色/运营参数、`cms_site` 与官网平台配置）；客户明细、业务审批等敏感事项不再默认持有；<br>② `site_operator` 删除 `cms_release`、`cms_release_item`、`cms_submission`、`cms_campaign_cost` 默认规则（正式发布/原始留资/费用需另行授权）；其余 `cms_*` 规则 `scope_spec.require_site=true`，`ScopeSpec.require_site` 在 `rule_matches` 强制目标站点等于当前会话站点——无站点范围会话与跨站访问一律 403；<br>③ `sales_manager` 业务 CRM 资源（lead/customer/contact/follow/opportunity/quote/demo/review/collaborator 等 25 项）由 `all_authorized` 收敛为 `self_and_subordinates`（主管按核定团队范围管理）；共享配置（公海池/分配规则/流程阶段/标签）保留配置职责；<br>④ 强制转移改为显式授予：`transfer_customer` 额外校验 `crm_sensitive/customer_transfer`（默认无内置角色持有，可按账号/角色显式授予；`it_b2_qa01` 演示未授予 403、显式授予后 200）；<br>⑤ 配套范围修正：公海客户（`ownership='pool'`）标记 `shared+unassigned+claimable`（销售可按 `sm0202-2-a01` 领取、主管可管理），待分配线索仍 `unassigned` 仅主管范围，人工核实咨询（`result='review'`）标记 `unassigned` 仅主管处理；<br>⑥ 测试夹具：`b2_integration` 管理员账号额外绑定 `sales_manager` 并设为测试员工上级、显式授予 `crm_sensitive/customer_transfer`，另建纯 `org_admin` 账号验证 CRM 接口 403 | 迁移与回退脚本；`it_b2_qa01_role_least_privilege`：断言默认规则（org_admin crm_* 0 条、site_operator 敏感资源 0 条且 cms_* 均 require_site、sales_manager crm_customer 无 all_authorized 均为 self_and_subordinates）；纯 org_admin 读/建客户与线索列表 403；site_operator 本站在线 200、跨站写 403、正式发布 403、原始留资列表 403、无站点范围会话读站点页面 403；sales_manager 下属客户 200、非团队客户 403 且列表不泄漏、未授予强制转移 403、显式授予后 200 |
| B2-QA-02 | 空 `Origin:` / 空 `Referer:` 被当作已提供来源，200 落库 | **改代码**：`verify_public_request` 先对 Host/Origin/Referer 做 `trim` 并过滤空串（空值等同缺失）；写请求要求非空 Origin 或 Referer 且与站点域名同源，否则 `403 ORIGIN_FORBIDDEN`。校验在全部公开写接口统一入口（表单提交、访客会话、咨询建会话/发消息、访客上传三步）执行 | `it_b2_qa02_empty_origin_referer_rejected`：对 4 类公开写接口分别发送空 Origin、空 Referer 及两者皆空，全部 403 ORIGIN_FORBIDDEN；断言 `cms_submission`（除 1 条正常同源）、`cms_chat`、`sys_upload`、`cms_visitor_session` 零落库且空头 payload 未入库 |
| B2-QA-03 | `SM0228-1-A03` 未校验审批人与依据，同人自审直接 200 active | **改代码**（SM0228-1-A03：审批人/全部通过且未过期/校验审批依据；SM0228 字段 `approval_id` 绑定 `wf_instance`）：`transition_quote` 对 A03 强制要求 `approval_id`，锁定 `wf_instance` 校验 `resource='crm_quote'`、`object_id=报价`、`action='sm0228-1-a03'`、`source_version=当前报价行版本`、`state='approved'`、未消费；申请人必须为报价人（seller）账号、复核人 `decided_by` 非申请人且必须等于当前操作人、并通过 `hope_iam::reviewer_can_review` 复核资格校验；通过后一次性消费（写 `consumed_at/consumed_by`）并将 `approval_id` 回写报价；任何不满足返回 `422 02_078_APPROVAL` 且不消费、不改报价。B2 无审批创建接口，因此缺少合法预置审批单时 A03 一律不得放行（A02 免审出具分支保持不变） | `it_b2_qa03_quote_approval_binding_and_self_review`：无审批依据 422；审批单对象/动作/源版本不符分别 422；申请人销售本人调用（自审）422 且未消费；非指定复核人 403/422；指定复核人合法审批 200 active、报价 `approval_id` 回写、审批单 `consumed_by=复核人`；模拟回退报价后复用同一审批单 422 且报价保持 pending |
| B2-QA-04 | 状态动作忽略 `If-Match` | **改代码**（统一按 B1 `transition_site`）：所有 B2 状态/流转动作加载行锁后调用 `hope_iam::check_if_match(true, if_match, row_version)`，缺失 `428 VERSION_REQUIRED`、旧版本 `412 STALE_VERSION`。覆盖：`transition_quote/opportunity/customer/demo/chat/page/domain/directory/seo_rule/seo_issue/prompt`、`transition_lead/follow_plan/pool/review/inquiry`、`transition_customer_contact/collaborator/route_rule/route_member/pipeline`、`transition_version`（页面/内容/内容版本）、`transition_form`、`transition_submission` 等全部 B2 流转服务（`advance_stage`/`transition_lead` 既有校验保留）；处理器统一传入 `if_match(&headers)`；`b2_integration` 夹具自动按目标当前版本带入（显式版本用于 412 负向） | `it_b2_qa04_transition_if_match_required_and_stale`：对 18 类动作（域名、栏目、页面、页面版本、表单、提交、SEO 规则/问题、会话、线索、公海池、客户、商机、报价、演示、跟进计划、复核、咨询）逐一发送无 If-Match（428 VERSION_REQUIRED）与旧版本 999999（412 STALE_VERSION）；前端 04 QA-06 需按协议在动作请求携带 If-Match（本轮不改前端） |
| B2-QA-05 | 回退脚本按 `cms_%` 通配删规则，误删 B1 `cms_site` 13 条 | **改代码**：`scripts/db/b2_cms_crm_rollback.sql` 第 1 步改为显式列出 B2（0004/0005）新增资源/动作删除，绝不通配 `cms_%`，保留 `cms_site` 与 `portal contexts/context_switch/me_profile` 等 B1 规则；`it_15_04` 回退前记录 `cms_site=13` 与 portal 基础规则数，执行 0010 回退与 B2 回退后断言 `cms_site` 仍 13 条、portal 基础规则不变、B2 规则清零 | `it_15_04_migration_separation_audit_rollback` 通过（8/8 b1 集成）；新增 `require_site` 与 org_admin 默认规则回退恢复断言 |
| B2-QA-06 | `PROJECT.md` D-006 引用 cancelled CI `51632057906`；`PROGRESS.md` 时间戳未更新 | **改文档**：`PROJECT.md` D-006 更正为「原运行 `51632057906` 因并发推送取消；成功验证为含测试提交 `0c8b83d` 的 `51632597298`」；`PROGRESS.md` 文首更新时间与 B2 行更新时间更新为最终提交北京时间 `2026-12-25 03:57`，并回填提交 `328fef7` 与 CI `51657143865` 及测试口径（新增 `it_b2_qa01~qa04`） | `python3 scripts/ci/check_docs.py` 通过；`docs/QUALITY.md` 由 05 维护，本轮不改其验收结论 |

> 测试口径更新：Rust 单元 23 + 集成 27（`b1_integration` 8 + `b2_integration` 19，新增 `it_b2_qa01_role_least_privilege`、`it_b2_qa02_empty_origin_referer_rejected`、`it_b2_qa03_quote_approval_binding_and_self_review`、`it_b2_qa04_transition_if_match_required_and_stale`）= **50 项**；本地 `cargo fmt --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace --all-features` 全绿。

## 15 B3 批次 S1：模块 03 合同管理（后端与契约，分支 `b3/contract`）

> 分支：`b3/contract`（从 `origin/b2/backend` 最新提交新建；不合并 main、不打 tag、不部署）。
> 依据：02 正式需求 §1、SRS §19；数据库详细设计 03.01–03.12、SM0301-1/SM0302-1~3/SM0303-1/SM0305-1/SM0306-1/SM0308-1/SM0311-1；API 接口详细设计模块 03（API-03-001～058）；系统页面及交互详细设计 UI-03-01～07；专项操作权限与状态机矩阵；跨模块衔接规则契约清单（CT-05/CT-06/CT-07/CT-13 等）。
> 口径：本文件记录 S1 实际落地的契约、迁移回退、权限与差异登记；与正式需求冲突处以正式需求为准并登记。

### 15.1 工程结构

- 新增 crate `crates/contract`（`hope-contract`）：`models.rs`（请求 DTO）、`state.rs`（SM0301-1/SM0302-1~3/SM0303-1/SM0305-1/SM0306-1/SM0308-1/SM0311-1 状态机）、`service.rs`（模板/合同/版本/签署/生效依据/变更/开放/复核/主档维护/人工流转/生效联动）、`query.rs`（12 类记录服务端筛选+游标分页+详情）、`mask.rs`（合同资源与客户门户字段级裁剪 `field_modes` 与默认掩码）、`portal.rs`（客户中心只读合同 008/009/010）。
- `apps/api/src/handlers/b3.rs`：API-03-001～034 与门户 008～010 处理器；`records.rs` 对 `ct-*` 资源转交 `hope_contract::query`（列表 `page` 结构与 `03_0xx_FILTER/CURSOR` 错误码、详情 `03_0xx_HIDDEN`）。
- `crates/crm/src/crm.rs` 新增 `mark_opportunity_won_by_contract`（归属模块写商机/客户，供合同生效同事务调用）；`crates/core/src/authz.rs` 将 `ct_*` 与 `crm_*` 同等视为业务对象（主体硬隔离 + 规则数据范围，客户侧由门户接口按当前企业与逐单披露复核）；`crates/iam/src/service.rs` 的 `load_target`/`table_for_resource` 增加 12 类 `ct_*` 对象范围解析（主体、归属员工/部门祖先链、客户、有效协作人）；`crates/core/src/permissions.rs` 登记 58 个 `API-03-xxx` 权限点。

### 15.2 迁移与回退

- 迁移 `migrations/20261224001100_b3_contract.sql`（只追加，不改写已发布迁移）：12 张 `ct_*` 表（字段、唯一性、索引、外键与 CHECK 按 03.01–03.12）；`crm_opportunity` 追加可空列 `won_amount numeric(20,2)`；新增 176 条 `ct_*` 最小权限规则（不使用 `*` 通配）。
- 回退 `scripts/db/b3_contract_rollback.sql`：仅删除 `resource LIKE 'ct\_%'` 规则、`crm_opportunity.won_amount` 列与 12 张 `ct_*` 表，并移除 `_sqlx_migrations` 的 0011 记录；不触碰任何 B1/B2 规则与表数据（B1 `cms_site` 13 条、B2 `crm_*`/`cms_*`/`desk_todo`/`pr_*` 规则与表保持原样）。
- 追加迁移 `migrations/20261225001200_b3_contract_review_binding.sql`（05 独立验收阻断修复，只追加）：① `ct_party_sign.registered_by`（登记人，含历史数据按 `ct_event` 签署 actor 回填与索引，B3-QA-01）；② `ct_event.version_id` 允许为空 + `ct_event.template_id` + 维度增加 `template` + 主体约束 `version_id IS NOT NULL OR template_id IS NOT NULL`（模板流转事件，B3-QA-09）。回退脚本 `scripts/db/b3_contract_rollback.sql` 同步移除 `_sqlx_migrations` 的 0011 与 0012 记录（表删除即一并移除新增列/约束）。
- 回退顺序：`b3_contract_rollback.sql`（0012+0011）→ B2（0005→0004）→ B1（0003→0002）。已在 `it_15_04_migration_separation_audit_rollback`（B1 既有集成测试）与 `it_03_04_migration_rollback_preserves_b1_b2`（新增）中演练并断言重新迁移成功。
- 未建物理外键的登记（因归属表属后续批次）：`ct_effect_basis.claim_id`（`fin_claim` 属 B4，保留 UUID 列与索引，不建外键）；`ct_event.history_id`（`sys_state_history` 表未建，暂存同事务审计事件 `sys_audit.id`，状态动作同事务写入审计；保留唯一约束）。其余外键按设计建立。

### 15.3 58 个接口与状态机落地

- 业务操作 11 项（001–011）：模板登记（变量白名单校验，同主体同模板号递增修订）、起草合同（按主体取号 `HT-<主体短码>-<北京日期>-<6 位随机>`，校验主体/客户/商机一致/续签关联原合同/模板可用）、编制版本（锁报价行校验剩余数量与金额、替代版本先释放原占用、固定/浮动分列、分期合计=含税固定额、模板必填变量核验、金额全定点 `BigDecimal` 舍入到分）、登记签署凭证（仅最新锁定版本、仅线下 `offline`）、核验生效依据（条件须属约定 `effective_rule.events`、凭据文件 `ready`、幂等 upsert）、提交补充协议（仅当前有效版本）、开放合同资料（成员须与签约客户一致且启用、scope 白名单）、客户中心列表/详情/凭据（008/009/010）、签署拒签与复核（011，双人复核）。
- 资料维护 1 项（012）：`PATCH /staff/records/ct-contract/{id}`，仅 `title`；`active/terminated/void` 返回 `409 03_012_LOCKED`，空变更 `422 03_012_EMPTY`。
- 人工流转 22 项（013–034）：全部要求 `Idempotency-Key` 首响应快照与 `If-Match`（缺失 428 `VERSION_REQUIRED`、旧版本 412 `STALE_VERSION`）；动作编码按矩阵，允许同义边（016 接受 a03/a04、021 接受 a05/a06、026 接受 a05/a06/a07、028 接受 a06/a07、033 接受 a02/a03）；响应统一 `{id, <状态字段>, row_version, action_code, history_id}`，`history_id` 取同事务审计事件 `sys_audit.id`。
  - 合同三状态维度：`sign_state`（unsigned/partial/signed，SM0302-1）、`legal_state`（draft/pending/active/terminated/void，SM0302-2）、`delivery_state`（pending/running/paused/completed/ended，SM0302-3）；`ct_version.state`（draft/review/locked/active/replaced/void，SM0303-1）；`ct_change.status`（draft/review/signing/active/withdrawn，SM0308-1）；`ct_delivery_job.state`（pending/running/done/unknown/failed，SM0311-1）；`ct_quote_use.state`（reserved/active/released，SM0305-1）；`ct_party_sign.status`（pending/signed/returned/review，SM0306-1）；`ct_template.active`（SM0301-1）。
- 记录列表 12 项（035–046）：服务端按接口白名单筛选（非法筛选 `422 03_0xx_FILTER`）、keyset 游标分页（`limit` 1..=100，默认 20；非法游标 `400 03_0xx_CURSOR`）、`page.has_more/next_cursor`；金额/数量/税率字段以十进制字符串输出；逐行逐对象鉴权后过滤。
- 记录详情 12 项（047–058）：逐对象鉴权，不存在或不可见统一 `404 03_0xx_HIDDEN`（含越权，避免泄露存在性）；金额字段以十进制字符串输出。

### 15.4 审批凭据（沿用 B2 `wf_instance` 消费侧模型）与状态推进

- 统一经 `hope_iam::validate_approval`：审批单须 `state='approved'`、绑定 `resource/object_id/action/source_version`（目标行当前 `row_version`）、申请人=当前操作人、复核人 `decided_by` 非申请人且具备范围资格（`reviewer_can_review`）、一次性消费（`consumed_at/consumed_by`）；缺失/不符一律 `422 03_0xx_EVIDENCE` 且不消费。
- 需审批动作：待生效（`ct_contract/sm0302-2-a01`）、终止（`ct_contract/sm0302-2-a04`）、未生效合同启动例外（`ct_contract/sm0302-3-a01`）、版本废止（`ct_version/sm0303-1-a06|a07`）、变更送审/通过（`ct_change/sm0308-1-a03`）、变更生效（`ct_change/sm0308-1-a04`，原单未带时消费）、变更审批中撤回（`ct_change/sm0308-1-a06`）。
- B3 无审批创建接口且 58 个接口未列“版本通过/变更通过”独立端点（见 B3-D-01）：`API-03-027 送审` 与 `API-03-029 变更送审` 携带 `approval_id` 时，一次性消费绑定 `sm0303-1-a03` / `sm0308-1-a03` 的已通过审批单，连续完成 A01 送审 + A03 通过（版本 `draft→locked` / 变更 `draft→signing`）；未携带 `approval_id` 时仅执行 A01 进入 `review` 并登记挂起（`pending: approval_center_b5`），等待 B5 审批中心。

### 15.5 关键业务口径（A 口径）

1. **生效触发商机成交（幂等）**：`SM0302-2-A03` 生效时以 `ct_event.event_key = ct_contract:{id}:effect` 唯一约束保证同一合同只联动一次；`crm_opportunity.state='won'`、`won_at`、`won_amount` = 该商机下全部生效合同固定含税额之和（首份触发成交，分签仅累加差额）；客户 `lifecycle` 由 `prospect` 更新为 `won` 并写 `first_won_at/last_won_at`；商机已 `lost` 拒绝生效。B2 手工赢单 `02_016_WON` 保持不变。重复确认生效（合同已 `active`）返回原结果（`repeated=true`，不重复累加、不重复生成计划/待办/通知）。
2. **生效联动**：生效版本 `locked→active`（同合同既有生效版 `→replaced`，`uq_ct_version_03` 保唯一）；报价占用 `reserved→active`；按标的生成 `ct_delivery_job`（固定且有产品/赠送 → `license`；按次/按人天 → `service`；其余固定 → `project`；唯一键 `(line_id, action, business_key)` 幂等，初始 `owner_id=NULL` 待领取）；写 `ct_event kind='effect'`。
3. **§19.1 分期示例与跨批应收/开票（含首款到账门槛 B3-QA-02）**：`payment_terms` 合计必须等于含税固定额（`422 03_003_PLAN`）；比例分摊工具 `split_by_ratio` 支持 50/30/15/5% 与分位尾差计入末期（单测锁定 100,000→50,000/30,000/15,000/5,000）。生效时按 `trigger`（生效/上线/验收/质保结束）写入节点事实：生效触发期次写 `ct_event kind='installment_trigger'`（含金额、账期到期日），其余写 `installment_pending`，均为 `event_key` 唯一幂等；同时写幂等通知 `ct_event kind='notify'`（`target=finance`）与合同负责人 `desk_todo`（`node_key=installment:{n}`）。**不建应收/发票/预收核销**（B4 财务读取事实生成）；上线/验收/质保节点由 B3 S2 交付与 B4 资产/财务触发，本批仅提供事实模型与生效期次触发。**首款到账条件（`is_first_payment_key`）**：`API-03-005` 缺 `receipt_id` 一律 `422 03_005_BASIS` 且不写依据；必须提供 B4 `fin_claim` 中状态 `approved`、归属客户与合同一致、认领额 ≥ 约定 `first_amount` 的已认领预收款，依据金额取认领额；`evaluate_ready` 在核验与生效时均复核认领仍有效；**B4 `fin_claim` 未接入时首款条件一律不可 `ready`、合同保持 `pending`、商机不 `won`（不伪造正向）**，B4 真实首款到账链路在 S1 标「跨批未验/阻断」，仅以隔离库 B4 夹具（临时 `fin_claim` 表）验证代码路径。
4. **线下签署件归档 + 双人复核（绑定登记人，B3-QA-01）**：`API-03-004` 仅锁定版本、仅线下渠道（电子签约独立启用，未启用返回 `422 03_004_SIGNATURE`），登记签署件与签署时间并在 `ct_party_sign.registered_by` 记录登记员工；`API-03-011` 复核决定 `approve/return` 必须由非合同经办人且非该记录登记人的另一名有权限员工执行（`409 03_011_SIGN_STATE`，拒绝后不写 `checked_by`），`checked_by` 记录复核员工；`齐签`（015）要求甲/乙双方最新签署记录均为 `signed`、凭据文件 `ready`、存在登记人、且 `checked_by` 非空且既非经办人也非登记人，否则 `409 03_015_GUARD`。审计 `changes.after.signer` 经核心脱敏规则输出掩码（`甲**`，B3-QA-06）。
5. **客户侧只读（UI-03-07）**：客户会话 + 当前企业 + 成员启用 + 站点准入（`iam_member_site`）+ 逐单 `ct_disclosure`（未撤销、版本 `locked/active`、合同 `draft/pending/active`）同时有效；未披露 404，撤销 `403 03_009_REVOKED`，未开放凭据 `409 03_010_DISCLOSURE`，站点/成员失效列表 `409 03_008_PORTAL_CONTRACT`；按披露 `scope` 裁剪字段：`amount`/`payment_nodes` 才返回金额，`signature`/`attachments` 才返回 `file_ids` 与凭据列表（仅本企业已披露版本，不返回成本/审批意见/内部字段）。
6. **作废/废止/终止**：作废（draft/pending→void）与版本废止（draft/locked→void）释放对应 `ct_quote_use`（`reserved→released`）并作废草稿/审批中/锁定版本；已签合同作废须双方依据（`evidence_ids`），否则 `409 03_021_GUARD`；终止（active→terminated）须审批，写 `ended_at`、`ct_event kind='terminate'`、幂等通知与负责人待办，不建调整单（B4）；履约完结（025）要求本合同生效及已替代版本（`active`/`replaced`）全部履约待办 `done`，否则 `409 03_025_GUARD`（变更生成新版本后原版未完成义务仍计入）。
7. **金额与字段**：全部金额/数量/税率以 `BigDecimal`/`NUMERIC` 计算，禁止浮点；接口金额/数量/税率输出十进制字符串（`to_jsonb` 数值列显式 `::text` 避免 JSON 浮点精度损失）；审计写入前经 `redact_json` 脱敏；审计与业务同事务。
8. **变更生效生成新版本（SM0308-1-A04，前端联调 BE-B3-CHANGE-VERSION-01）**：`API-03-030` 在同一事务内按原生效版本（`old_id`）生成新版本 `revision = 原版 + 1`（`prior_id = old_id`，沿用当事人、生效条件、服务条款与模板；`author_id = 当前核验人`；`signed_file_id = 首个签署依据文件`），原版 `active → replaced`（SM0303-1-A05）、新版本 `draft → active`、合同 `active_revision` 指向新版本；差额作用于 `impact.line_ids` 指定行（未指定时取首行固定行），行金额为负或调整赠送行 → `409 03_030_GUARD`；按各行税率重算未税与税额，保证 `含税 = 未税 + 税`；分期计划联动（正差额计入末期，负差额自末期起依次冲减，不足 → `409 03_030_GUARD`）；`ct_change.new_id` 回填新版本；`change_effect` 事实与 `notify` 通知记录 `old_version_id/old_revision/new_version_id/new_revision/delta/fixed_amount_before/fixed_amount_after`，并写 `version_replaced` 与 `version_change_active` 版本事件。**幂等**：变更已 `active` 时重复确认返回原结果（`repeated=true`，不重复生成版本、不重复累加差额、不重复通知）；`If-Match` 过期 `412 STALE_VERSION`；**旧版本号冲突**：原版已 `replaced`、合同 `active_revision` 已变化或同合同已存在下一修订号 → `409 03_030_GUARD`。**商机成交额联动（B3-QA-04）**：变更生效同事务按商机下全部 `active` 版本固定额之和重算并写回 `crm_opportunity.won_amount`（调用 `hope_crm::crm::mark_opportunity_won_by_contract`；正/负差额与同商机分签合同组合均按净额，不新旧重复相加；重复确认幂等）。
9. **字段级裁剪（`field_modes` + 默认掩码）**：`ct_*` 12 类记录的列表/详情与客户门户（`ct_contract`）统一执行 `hope_contract::mask::apply_ct_field_modes`：显式 `field_modes` 可对任意顶层字段及 `parties.<子字段>` 设 `full`（明文）/`masked`（掩码）/`hidden`（移除），掩码按字段语义（姓名保留首字 `张**`、邮箱/电话/证件/银行按对应掩码；**金额/数量/税额/比例等数值类字段按 PRODUCT 6.8.4 C-M01 统一输出固定 `***`，不显示位数**，B3-QA-08）；未配置时通用敏感键（地址、银行、开票、证件、联系方式等）默认掩码；合同个人字段 `signer`/`signers`/`parties.signers`/事件 `facts.signer` 默认掩码，显式 `full` 才明文；列表按最小字段投影（如 `ct_party_sign` 列表不输出 `signer`）；客户门户在披露 `scope` 裁剪之后再叠加当前账号/成员规则的 `field_modes`（例如 `amount` hidden 时不返回金额、`title` masked 时标题掩码）。列表分页先按 keyset 分批扫描并逐行鉴权，补齐 `limit` 条可见记录后再判定 `has_more`，受限账号不再出现空页/不足页（B3-QA-07）。
10. **履约待办执行人与结论（B3-QA-03）**：`API-03-032/033/034` 均要求当前员工为任务执行人（`ct_delivery_job.owner_id == 当前员工`；办理 A01 领取占用、他人已领取 `409 03_032_GUARD`；确认 A02/A03 与重试 A07 非执行人或未领取 `409 03_033_GUARD`/`03_034_GUARD`）；`conclusion` 在 032/033 必填 1..=1000 字；确认须提供成功凭据（`exempt` 任务须有免立项结论说明），否则 `409 03_033_GUARD`。
11. **编制版本与锁定版处置（B3-QA-05）**：`API-03-003` 遇既有 `locked` 版本一律 `409 03_003_GUARD`（不得自动 `void` 或释放报价占用），必须由主管经 `API-03-016` 换版（处置依据）与 `API-03-028` 废止（主管 + 处置依据 + 审批）处置；仅 `draft`/`review` 版本可被新版本替代（`review` 先撤回 A02 再废止 A06）。模板启停落 `ct_event`（`template_id` 主体、`dimension='template'`、`history_id` 关联同事务审计，B3-QA-09）。

### 15.6 最小权限规则（176 条，显式动作清单，无 `*` 通配）

| 角色 | 合同权限（要点） | 范围 |
|---|---|---|
| `org_admin` | 仅 `ct_template` create/list/read/sm0301-1-a01/a02（模板配置）；无合同业务数据权限 | all_authorized |
| `sales` | `ct_template` list/read；`ct_contract` create/list/read/update/version/sm0302-1-a02/sm0302-2-a01；`ct_version` list/read/sign/evidence/change/disclose/sm0303-1-a01；`ct_change` list/read/sm0308-1-a01/a05/a06；其余 `ct_*` 只读；`ct_party_sign` check；显式拒绝主管/核验/交付动作（终止/作废/换版/复审/版本废止/生效/变更生效/履约动作） | self_and_collab |
| `sales_manager` | `sales` 全部 + 主管动作：`ct_contract` sm0302-1-a03/a04、sm0302-2-a02/a04/a05/a06；`ct_version` sm0303-1-a06/a07/update（复核资格）；`ct_change` sm0308-1-a04/update（复核资格） | self_and_subordinates |
| `project_service` | `ct_contract` list/read + 交付主管 sm0302-3-a01~a07；`ct_delivery_job` list/read/sm0311-1-a01/a02/a03/a07；合同/版本/标的/凭据/开放/事件只读 | all_authorized |
| `finance` | `ct_contract` list/read/sm0302-2-a03（生效核验）；`ct_version` list/read/evidence；`ct_change` list/read/sm0308-1-a04（变更生效核验）；合同关联只读 | all_authorized |
| `auditor` | `ct_contract`/`ct_version`/`ct_event`/`ct_party_sign`/`ct_disclosure` 只读 | all_authorized |
| `customer_member` | `ct_contract` list/read/documents（门户只读，逐单披露与字段裁剪在服务端复核） | all_authorized |
| `site_operator` / `product_admin` | 无 `ct_*` 规则（默认无权限） | — |

### 15.7 测试与验证（真实 PostgreSQL 18 隔离库）

- 新增集成测试 `apps/api/tests/b3_integration.rs`（6 项，固定时钟 `2026-01-05T02:00:00Z`，每用例独立隔离库）：
  - `it_03_01_contract_lifecycle_effect_opportunity_installments`：模板登记/启停（含 B3-QA-09 模板启停 3 条 `ct_event`（`template_id`、`version_id` 空、`dimension=template`）与详情读取）、起草合同（主体/客户/商机一致、续签校验）、版本编制（缺 428/旧 412、节点不平 422 03_003_PLAN、报价超额 409 03_003_QUOTE_BALANCE、浮动预估不计固定额、替代版本释放占用）、送审与审批凭据（动作/版本不符 422、非申请人拒绝、一次性消费、跨合同复用 422；无凭据仅进入 review）、线下签署与双人复核（电子签约拒绝、未复核齐签 409、经办人自审 409、review/return/重签/approve；**B3-QA-01：主管（非经办人）登记后自复核 409 且 `checked_by` 为空、另一主管复核通过；经办人自复核 409；齐签拒绝 `checked_by==登记人`（SQL 篡改）409 03_015_GUARD，恢复后通过**）、齐签、换版（016）、**B3-QA-05：换版后锁定版本不可被编制新版本自动作废（409 03_003_GUARD、旧版仍 locked、报价占用仍 reserved），销售废止 403，主管携审批与处置依据 `028 a07` 废止后方可编制新版本**、待生效（缺审批 422、复审 018、重新待生效）、生效联动（商机 `won`+`won_amount=100000.00`、客户 `won`、报价占用 `active`、2 条履约待办、§19.1 第 1 期 50,000 触发 + 3 期待触发事实 + 1 条幂等通知/待办）、重复生效不重复累加、分签累加至 `120000.00`、B2 手工赢单仍 `422 02_016_WON`、生效审计范围。
  - `it_03_02_change_delivery_termination_void`：版本废止（处置依据/审批/释放预留）、变更单（非有效版本 409 03_006_BASE、错误行 422）、变更送审/审批中撤回（缺审批 422）/带审批进入 signing、**变更生效生成新版本**（缺签署依据 409；-8000 差额生成 v2：原版 `replaced`、新版本 `active`、`fixed_amount=92000.00`、`net=86792.45`、`tax=5207.55`、标的金额/单价 92000、分期 50000/30000/12000/0、合同 `active_revision=2`、`change_effect`/`notify` 事实含新旧版本号、`version_replaced`/`version_change_active` 事件；**B3-QA-04：变更后商机 `won_amount` 92000.00，同商机分签 20000 生效后 112000.00，+1000 变更后 113000.00，重复生效/重复变更确认不重复累加**；`If-Match` 过期 412；旧版本冲突：两变更同基于 v2 先者生效生成 v3、后者生效 409 03_030_GUARD；目标版本号已存在（v4 历史废止版本）→ 409 03_030_GUARD）、终止（销售越权 403、缺审批 422、合法终止 + `ended_at` + 通知）、终止后待生效变更 409、履约（启动/暂停/恢复/完结、未完待办 409；**B3-QA-03：领取后空结论确认 409、他人代确认 409、非执行人重试 409、执行人重试/再办理/确认通过**）、结束（026）、未生效开工缺审批 422、作废释放占用与版本、已签合同无依据作废 409。
  - `it_03_03_authz_isolation_idempotency_portal_lists`：纯 `org_admin` 业务 403、幂等快照同形/同键异内容 409/缺键 400、PATCH 缺 428/旧 412/空字段 422、越权（其他销售 404 隐藏/列表为空/动作 403、财务不可维护/不可编制版本）、跨主体隔离（详情 404、建合同 403）、客户中心（未披露 404、披露 scope 越界/非本企业成员 422、列表/详情/凭据、字段裁剪、撤权 403/409、站点准入 409、其他企业不可见）、12 类列表筛选与游标分页（含 `03_036_FILTER`/`03_036_CURSOR` 负向）、12 类详情与 `03_0xx_HIDDEN`、协作人可见、**B3-QA-07 受限账号（仅协作 1 份）`limit=1` 分页补齐可见项且 `has_more=false`**、拒绝审计留痕。
  - `it_03_04_migration_rollback_preserves_b1_b2`：回退脚本演练（12 表/176 规则/`won_amount` 移除；B1/B2 规则数与 `cms_site` 规则不变；B1/B2 表完整）与重新迁移恢复。
  - `it_03_05_field_modes_contract_customer`：字段级裁剪与默认掩码（前端联调项 2）——默认掩码（`ct_party_sign.signer`、`ct_version.parties.signers`、`ct_event.facts.signer` 默认掩码，企业名称/标题/金额明文；`ct_party_sign` 列表不输出 `signer`）；越权（非协作人查看签署记录 `404 03_052_HIDDEN`、版本 `404 03_049_HIDDEN`）；显式 `field_modes`：`signer` full 明文 / hidden 移除、`ct_contract` 列表与详情 `title` masked + `legal_state` hidden、`ct_version` `fixed_amount` masked（**PRODUCT C-M01：固定 `***` 不显示位数**）+ `parties.buyer` hidden + `parties.signers` full；**B3-QA-06：`sys_audit` 签署审计 `changes.after.signer` 已脱敏（`甲**`/`乙**` 或 `REDACTED`，非明文）**；客户门户（customer 资源）：披露 scope 含金额/签署件时正常返回，账号规则 `amount` hidden 裁剪金额、`title` masked 掩码标题、`list` hidden 移除列表 `title`，清理规则后恢复。
  - `it_03_06_first_payment_gate_and_b4_fixture`（**B3-QA-02**）：生效条件 `signed+first_payment`、`first_amount=50000.00`；缺 `receipt_id`（`null`）→ `422 03_005_BASIS`、不写依据、生效 `409 03_019_GUARD`、合同 `pending`、商机 `open` 且无 `won_amount`；随机 `receipt_id` 且 B4 `fin_claim` 未接入 → `422 03_005_BASIS`（不伪造已认领预收）、仍不 ready/不生效/不成交；隔离库 B4 夹具（临时 `fin_claim` 表）负向：金额不足 40000/未核实 `pending`/归属客户不符 → 422 且不写依据；有效认领 `approved`+归属一致+≥50000 → `ready=true`（依据金额取认领额 50000.00、`claim_id` 落库），认领撤销后生效 `409 03_019_GUARD`、商机仍 `open`，恢复后生效 `active`、商机 `won`+`won_amount=100000.00`。
- 更新 `apps/api/tests/b1_integration.rs` 的 `it_15_04_migration_separation_audit_rollback`：回退演练先执行 `b3_contract_rollback.sql`（断言 12 表与 176 条 `ct_*` 规则移除、B1 `cms_site` 与 B1/B2 规则总数不变、`won_amount` 列移除），再执行既有 B2/B1 回退与重新迁移（断言 12 张 `ct_*` 表恢复）。
- 新增单元测试：`hope-contract` 8 项（状态机边、编号、渠道/签署方、§19.1 比例分摊 50/30/15/5 与尾差、字段裁剪默认掩码/显式 full-masked-hidden/`parties` full 三项）；`hope-core` 权限目录唯一性测试自动覆盖新增 58 个 `API-03-xxx`。
- 本地门禁结果：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --workspace -- --test-threads=4` 全绿；测试口径：Rust 单元 31（core 15 + contract 8 + crm 5 + iam 2 + settings 1）+ 集成 33（b1 8 + b2 19 + b3 6）= **64 项**；`python3 scripts/ci/check_docs.py` 与需求归档 `sha256sum -c` 通过。CI 四任务结果见 `docs/PROGRESS.md` 与交付汇报。

### 15.8 契约差异与未决口径登记（B3-D-01～）

| 编号 | 事项 | 依据/冲突 | 保守处理 | 影响/后续 |
|---|---|---|---|---|
| B3-D-01 | 58 个接口未列 `ct_version` 通过（SM0303-1-A03）与 `ct_change` 通过（SM0308-1-A03）端点，且 B3 无审批创建接口 | API 模块 03 目录仅有送审/废止/变更送审/生效/撤回；矩阵 A03 要求审批依据 | 送审携带 `approval_id` 时一次性消费绑定 `sm0303-1-a03`/`sm0308-1-a03` 的已通过审批单并连续完成 A01+A03（版本 `locked`/变更 `signing`）；未携带仅进入 `review` 挂起并登记 `pending: approval_center_b5`；审批中撤回（A06）须审批依据，草稿撤回（A05）仅需原因 | B5 审批中心提供创建/决定接口后，可改为真实审批流驱动；`review` 状态数据已按模型落库 |
| B3-D-02 | `sys_state_history` 表未建（属后续批次），`ct_event.history_id` 外键无法落地 | 数据库设计 03.07 引用 `sys_state_history.id` | `history_id` 暂存同事务审计事件 `sys_audit.id`（保留唯一约束），不建物理外键；非状态事实（分期/通知）为 NULL；**模板启停已落 `ct_event`（`template_id` 主体、`version_id` 空、`dimension=template`，迁移 0012，B3-QA-09）** | 后续建立 `sys_state_history` 后可追加映射；`ct_event` 查询与凭据语义完整（模板事件经 `load_target` 模板主体鉴权） |
| B3-D-03 | `ct_effect_basis.claim_id` 引用 `fin_claim`（B4 未建表） | 数据库设计 03.12；05 B3-QA-02 | 保留 `claim_id` UUID 列与索引，不建物理外键；**首款到账条件强制校验 B4 `fin_claim`**（表存在时校 `approved`、归属客户/合同一致、认领额 ≥ `first_amount`，依据金额取认领额；表未接入时 `422 03_005_BASIS`，不得 `ready`/生效/成交，不伪造正向）；**B4 真实首款到账正向链路在 S1 标「跨批未验/阻断」**，仅以隔离库临时 `fin_claim` 夹具验证代码路径 | B4 建 `fin_claim` 后追加物理外键与预收余额/核销联动；§19.3 首款到账规则在 B4 接入并复验前不判通过 |
| B3-D-04 | 跨批应收/开票/业绩只写触发事实与幂等通知，不建应收/计划/业绩 | 任务口径与 SRS §19.3「分期条件满足才生成应收」；`fin_plan/fin_trigger/fin_receivable/perf_fact` 属 B4 | 生效写 `ct_event kind='effect'`、`installment_trigger/pending`、`notify(target=finance)` 与负责人 `desk_todo`；不写 `fin_*`/`perf_*` 表 | B4 财务按 `ct_event` 事实生成应收/开票与业绩，唯一键幂等；上线/验收/质保节点由 B3 S2 与 B4 触发 |
| B3-D-05 | 电子签约默认未启用 | SRS §19.3「首期支持线下签署件归档，第三方电子签约独立启用」 | `API-03-004` 仅接受 `offline/paper/线下`，其余 `422 03_004_SIGNATURE` | 电子签约启用需负责人另批并接入外部回执（`provider_ref` 列已预留） |
| B3-D-06 | 客户中心可查合同范围口径 | UI-03-07「仅显示明确开放且该账号有权访问的正式版本」 | 以逐单披露为准：披露未撤销 + 版本 `locked/active` + 合同 `draft/pending/active` + 成员启用 + 站点准入；`void/terminated` 合同不可见；金额/附件按披露 `scope` 裁剪，并在其后叠加当前账号/成员规则的 `field_modes`（hidden/masked/full） | 04 门户前端按 008/009/010 契约实现；`API-15-010` 客户授权附件下载属模块 15/B6，不在本批 58 项内 |
| B3-D-07 | 履约待办 `owner_id` 与领取 | 数据库设计 03.11 `owner_id` 可空；矩阵 SM0311-1-A01「任务可领」 | 生效生成待办时 `owner_id=NULL`（待领取），`API-03-032` 办理时由执行人占用（已被他人占用 `409 03_032_GUARD`）；待办 `failed/unknown` 系统动作（A04–A06）暂无 API，由后续交付/重试机制或运维写入 | B3 S2 项目交付按待办生成立项/授权；`034` 重试沿用原业务键去重 |
| B3-D-08 | 已签合同作废/换版/结束的处置依据 | 矩阵 A03/A04/A05/A06/A07 前置条件「原签件已依法处置」「终止处置确认」 | 换版须 `evidence_ids`；已签合同作废须 `evidence_ids`；结束须合同已 `terminated/void` 或 `evidence_ids`；`API-03-012` 主档仅在 `draft/pending` 可改，`active/terminated/void` 冻结 | 证据文件为 `sys_file` 就绪文件；审计与 `ct_event.proof_id/facts` 留痕 |
| B3-D-09 | 记录列表/详情契约对齐 | B1-FE-08 旧差异（通用记录列表无筛选/分页/`page`） | 模块 03 的 12 类列表由 `hope_contract::query` 单独实现白名单筛选、keyset 游标与 `page`；金额/数量/税率以字符串输出；详情越权与不存在统一 `404 03_0xx_HIDDEN` | 其他模块列表维持既有行为；前端按模块 03 契约对接 |
| B3-D-10 | `ct_line.gift` 与 `max_qty` 输入 | API-03-003 明细输入未含 `gift/max_qty`；数据库设计 03.04 要求赠送金额为零 | `unit_price=0` 推导 `gift=true`（CHECK 金额=0）；`max_qty` 暂存 NULL（按次/按人天以 `pricing` 标记浮动，预估额单列不计固定签约额） | 浮动上限输入待后续接口补充；当前不阻塞 §19.1 分期示例 |
| B3-D-11 | 合同协作人 `ct_member` 无写接口 | 58 项接口未含协作人维护；UI-03-02 仅列表/详情 | 表与鉴权范围（有效期内协作人可读合同及关联对象）已落地；写入口由后续批次/管理动作补充（本批以数据夹具验证协作可见） | 不阻塞主流程；协作不自动参与提成（B4 口径） |
| B3-D-12 | 合同/项目/工单 §19 其余规则 | SRS §19.2 例外 5 项与 §19.3 规则涉及财务、工单、资产与项目 | §19.1 分期示例与尾差已实现并单测/集成验证；§19.2 第 4 项「上线凭据重复提交」以节点事实唯一键与幂等通知实现；其余例外（减价调应收/反核销/可退余额、多合同到账核销、新需求转变更、账单异议）由 B3 变更差额事实 + B4 财务实现/登记；§19.3 合同生效条件、线下签署、合同拆分项目、维护权益、应收开票、对账、退款调整按批次归属登记 | B3 S2/S3 与 B4 必验；不在 S1 宣称 §19 全部通过 |
| B3-D-13 | `ct_contract.currency` 与多币种 | 正式需求 §1.1 每份合同一种币种；一期人民币结算 | 固定 `CNY`，不提供币种切换；跨版本不可更换（版本无币种列，按合同） | 多币种不在首期范围 |
| B3-D-14 | `ct_template` 多启用修订并存 | 数据库设计 03.01「一个主体一种合同的模板修订」 | 同主体同模板号登记递增 `revision`；允许多修订并存（历史合同不改写），编制版本取该主体+类型最新启用模板并核验必填变量；停用仅禁止新引用 | 如需强制仅一版启用可追加动作，本批不扩大 |
| B3-D-15 | 变更生效（API-03-030）生成新版本口径（前端联调 `BE-B3-CHANGE-VERSION-01`） | 变更单 `new_id` 指向新版本；原版保留并标记已替代；差额事实须与版本号一致；§19 变更按差额联动 | 同事务生成 `revision = 原版+1` 新版本并激活、原版 `replaced`、合同 `active_revision` 更新；差额作用于 `impact.line_ids`（或首行固定行），按行税率重算未税/税额；分期正差额计末期、负差额自末期依次冲减；`change_effect`/`notify` 事实携带新旧版本号；重复生效幂等返回 `repeated=true`；原版变化/目标修订号已存在 `409 03_030_GUARD`，`If-Match` 过期 `412` | 新版本标的明细为新行（不复制 `ct_quote_use`，不重复占用报价）；不重复生成整单履约待办，履约/应收调整由差额事实与 `impact` 承接；完结（025）跨 `active/replaced` 版本累计义务 |
| B3-D-16 | 合同资源字段级裁剪与默认掩码（前端联调项 2） | AGENTS §5 字段权限与返回字段一致；02 正式需求 §1.2；PRODUCT 6.8.4 C-M01「不显示位数」 | `ct_*` 列表/详情与客户门户统一执行 `field_modes`：顶层任意字段与 `parties.<子字段>` 支持 `full/masked/hidden`；默认掩码通用敏感键与合同个人字段（`signer`/`signers`/`parties.signers`/`facts.signer`），显式 `full` 才明文；**金额/数量/税额/比例等数值类字段 `masked` 统一输出固定 `***`（不显示位数，C-M01）**；客户门户先按披露 `scope` 裁剪再叠加账号规则 `field_modes`；审计/日志签署人经核心脱敏规则输出 `甲**`（B3-QA-06） | 默认不掩码企业名称/标题/金额（避免阻断正常业务展示）；如需按角色隐藏/掩码金额或标题，通过 `iam_rule.field_modes` 配置（已由 `it_03_05` 验证列表与详情一致）；无新增迁移 |
| B3-D-17 | 变更生效后商机成交额重算（B3-QA-04） | TECH §15.5 第 1 条 `won_amount = 商机下全部生效合同固定额之和`；02 正式需求 §1.4/§19.2 不新旧重复相加 | `API-03-030` 生效同事务按 `SUM(active 版本 fixed_amount)` 重算并写回 `crm_opportunity.won_amount`（复用 `mark_opportunity_won_by_contract`）；正/负差额与同商机分签组合均按净额；重复确认返回原结果不再重算 | 变更撤销/终止的成交额调整随 B4 财务与后续变更流程；S1 仅变更生效与合同生效两条路径 |
| B3-D-18 | 双人复核绑定登记人（B3-QA-01）与履约待办执行人（B3-QA-03） | 05 §15.3；矩阵 SM0306-1/SM0311-1；API-03-033 `conclusion` 必填 | 迁移 0012 增 `ct_party_sign.registered_by`（历史按签署事件 actor 回填）；`approve/return` 拒绝经办人与登记人、齐签同步比对；履约待办 032/033/034 强制 `owner_id == 当前员工`，032/033 `conclusion` 必填 1..=1000，非 `exempt` 确认须成功凭据 | 前端复核按钮按登记人禁用（04 处理）；历史数据回填失败（无签署事件）的记录齐签时要求登记人存在，保守拒绝 |
| B3-D-19 | 编制版本不得自动作废锁定版本（B3-QA-05） | 矩阵 SM0302-1-A03/A04、SM0303-1-A06/A07；PRODUCT 3.4.3「锁定版本需先换版或废止」 | `API-03-003` 遇 `locked` 一律 `409 03_003_GUARD`；仅 `draft/review` 可由新版本替代（`review` 撤回 A02+废止 A06）；锁定版须主管经 016 换版与 028 废止（处置依据+审批） | 不新增迁移；前端在锁定版场景引导换版/废止（04 处理） |

### 15.9 已知边界与后续批次

- **首款到账正向链路（B4 `fin_claim` 认领/核实/余额）在 B4 接入前标「跨批未验/阻断」，S1 不伪造通过**；
- B3 S1 仅模块 03 合同管理后端与契约；项目交付（模块 04）、工单（模块 05）及 §19 端到端验收属 B3 后续 S；应收/到账/核销/开票/对账/提成/资产（模块 06/07/08）属 B4；审批中心（模块 10）属 B5；客户附件下载（API-15-010）属模块 15/B6。
- 模板正文导出/打印/附件打包、电子签约、合同到期提醒与续费商机（`asset_renewal` 属 B4）、合同检索报表（模块 14）、`ct_member` 写接口、履约待办系统失败/未知动作 API 未在本批实现，均登记后续批次；前端（`apps/admin-web`、`apps/web`）未改动，由 04 按本契约对接。

## 16 B3 批次 S2：模块 04 项目交付（后端与契约，分支 `b3/project`）

> 分支：`b3/project`（从 `origin/b3/contract` 最新 `76d2d13` 新建；不合并 main、不打 tag、不部署）。
> 依据：02 正式需求 §2、SRS §19；数据库详细设计 04.01–04.18 与 SM0401-1/SM0404-1/SM0405-1/SM0406-1/SM0407-1/SM0411-1/SM0412-1/SM0413-1/SM0415-1；API 接口详细设计模块 04（API-04-001～094）；系统页面及交互详细设计 UI-04-01～11（客户 UI-04-09/10/11）；跨模块衔接规则契约清单 CT-05/CT-06；跨模块业务一致性检查报告。
> 口径：延续负责人批准的 A 口径与 B3 S1 约定；本文件记录 S2 实际落地的契约、迁移回退、权限与差异登记，与正式需求冲突处以正式需求为准并登记。

### 16.1 工程结构

- 新增 crate `crates/delivery`（`hope-delivery`）：`models.rs`（请求 DTO）、`state.rs`（SM0401-1/SM0404-1/SM0405-1/SM0406-1/SM0407-1/SM0411-1/SM0412-1/SM0413-1/SM0415-1 状态机）、`service.rs`（18 类业务操作/建档/维护/人工流转与 CT-05/CT-06 节点评估）、`query.rs`（18 类记录服务端筛选+游标分页+详情与字段策略裁剪）、`portal.rs`（客户中心 UI-04-09/10/11：项目/验收/变更门户）。
- `apps/api/src/handlers/project.rs`：API-04-001～094 处理器（业务操作 18、建档配置 1、资料维护 2、人工流转 37、门户读写 6）；`records.rs` 将 `pm-*` 资源转交 `hope_delivery::query`（`04_0xx_FILTER/CURSOR/HIDDEN` 错误码、`page` 结构）。
- `crates/contract/src/pm_link.rs`（合同模块归属写入）：履约待办 `ct_delivery_job` 立项领取/完成、分期触发事实 `ct_event`（`installment_trigger`/`notify`/`delivery_node`）与调整事实 `installment_adjust`、合同负责人待办；交付模块只调用合同模块业务函数写合同表，不绕过归属模块。
- `crates/core/src/authz.rs` 将 `pm_*` 与 `crm_*`/`ct_*` 同等视为业务对象（主体硬隔离 + 规则数据范围，客户门户由门户接口复核）；`crates/iam/src/service.rs` 的 `load_target`/`table_for_resource` 增加 18 类 `pm_*` 对象范围解析（主体/客户取主合同与项目、归属项目经理/责任人、部门取主岗、协作人含合同经办/合同协作人/项目成员）；`reviewer_can_review` 对 `pm_*` 资源增加 `list/read` 范围兜底作为复核资格；`crates/core/src/permissions.rs` 登记 94 个 `API-04-xxx` 权限点。

### 16.2 迁移与回退

- 迁移 `migrations/20261224001200_b3_project.sql`（只追加，不改写已发布迁移）：18 张 `pm_*` 表（字段、唯一性、索引、外键与 CHECK 按 04.01–04.18）+ 170 条 `pm_*` 最小权限规则（显式动作清单，无 `*` 通配）。
- 追加迁移 `migrations/20261225001300_b3_s2_fix.sql`（0013，S2 阻断整改）：① `project_service` 的 `pm_project` A05/A07/A08/A09 规则 `scope_kind` 由 `all_authorized` 收敛为 `self_and_collab`（对象级校验由服务端按项目成员/项目经理/交付主管复核）；② 既有 `pm_scope.line_id` 与 `ct_delivery_job.line_id` 按 `ct_line.stable_key` 迁移指向合同 active 版本对应标的（不新增表列、不删除数据，唯一键冲突行保留由服务端稳定键解析兼容）。
- 回退 `scripts/db/b3_project_rollback.sql`：仅删除 `resource LIKE 'pm\_%'` 规则、逆序删除 18 张 `pm_*` 表并移除 `_sqlx_migrations` 0012/0013 记录；不触碰 B1/B2/B3 规则与表数据（B1 `cms_site` 13 条、B2 `crm_*`/`cms_*`/`desk_todo`/`pr_*`、B3 `ct_*` 176 条与 `crm_opportunity.won_amount` 保持原样）；`sys_audit` 保留。单独回退 0013 使用 `scripts/db/b3_s2_fix_rollback.sql`（恢复 A05/A07/A08/A09 为 `all_authorized` 并移除 0013 记录；`line_id` 指向 active 版本同 `stable_key` 标的属等价修复，不恢复 `replaced` 旧 UUID）。
- 回退顺序：`b3_project_rollback.sql`（0012）→ `b3_contract_rollback.sql`（0011）→ B2（0010→…→0004）→ B1（0003/0002）。已在新增 `it_04_06_migration_rollback_preserves_b1_b2_b3` 与 B1 既有 `it_15_04_migration_separation_audit_rollback` 中演练并断言重新迁移恢复（18 表/170 规则）。
- 未建物理外键的登记（归属表属后续批次）：`pm_requirement.ticket_id → svc_ticket`（B3 S3 工单）、`pm_deployment.env_id → asset_env` 与 `release_id → pr_release`（B3 S3/B4）、`pm_handover.asset_id → asset_instance`（B4）与 `group_id → svc_group`（B3 S3）；保留 UUID 列与索引，不建外键。其余外键按设计建立。

### 16.3 94 个接口与状态机落地

- 业务操作 18 项（001–011、012–014 门户、015–018）：按合同立项（锁合同、校验标的可用数量与累计分配、领取项目类履约待办、提前开工批准一次消费）、设定里程碑（权重 0–1 且合计≤1）、登记需求（验收依据必填）、拆分任务（负责人须属项目、前置依赖同项目去重防跨项目）、登记工时（任务成员、项目期间、单日≤24h）、登记风险、拟定变更（服务端冻结原基线）、登记缺陷（发现版本与交付版本比对）、申请上线窗口（检查项全通过、回退方案齐备、阻断缺陷/风险禁上线）、登记交付版本（文件就绪校验、同编码递增 revision 保留旧版）、发起验收（冻结交付清单与授权验收人、开放交付版本可见、未决轮次拒绝）、登记售后移交（材料就绪校验）、新建项目模板（结构校验、同 code 递增 revision、初态停用）、修改项目/任务资料（空变更 422、冻结阶段 409）。
- 人工流转 37 项（022–058）：全部要求 `Idempotency-Key` 首响应快照与 `If-Match`（缺失 428 `VERSION_REQUIRED`、旧版本 412 `STALE_VERSION`）；动作编码按矩阵，允许同义边（项目终止 029 承载 A09–A13 按当前状态匹配、任务取消 044 承载 A07–A09、需求/缺陷/上线同动作用于多来源边）；响应统一 `{id, <状态字段>, row_version, action_code, history_id}`，`history_id` 取同事务审计事件 `sys_audit.id`。
  - `pm_project.status`（SM0401-1）：draft/planned/running/review/accepted/archived/paused/ended；A01 编制计划校验范围、A02 开工校验权重合计=1 且合同生效或例外批准、A03 提验校验必交齐无阻断、A04 客户退回由 API-04-014 驱动、A05 通过需审批+整体验收核准（在线确认或线下双人复核；线下补签与在线通过同事务写验收节点/CT-06 触发/通知/待办）、A06 归档校验移交与阻断遗留、A07 暂停需审批、A08 复工、A09–A13 终止登记未履约。对象级校验：A05 限项目经理或项目有效成员；A07/A08/A09–A13 限项目经理或交付主管（项目经理的上级管理链或经理所在部门及祖先部门在任负责人）；其余协作者越权 403。
  - `pm_template.active`（SM0404-1）、`pm_milestone.result`（SM0405-1，确认凭据必填并写节点事实、撤销/取消需审批并写调整事实）、`pm_requirement.state`（SM0406-1，核准需审批并自动拆任务、转变更自动建变更草稿、拒绝记录理由）、`pm_task.state`（SM0407-1，开始校验前置依赖、阻塞须责任人/预计日期、验证人与责任人分离、取消校验运行中后续依赖）、`pm_change.status`（SM0411-1，申请无审批进入 review 挂起、驳回/请求确认/内部调整/确认/关闭按审批策略，客户门户驱动 A05/A06）、`pm_defect.status`（SM0412-1，修复须证据、复测人与责任人分离、重开）、`pm_deployment.result`（SM0413-1，部署需审批与无阻断校验、验证须证据、失败/回退与已触发上线节点调整）、`pm_acceptance.conclusion`（SM0415-1，客户在线确认/退回、撤销需审批并写应收调整事实）。
  - 派生视图：`pm_worklog` 结算（pending/approved/billable 由 `approved_by/billable` 派生）、`pm_risk` 处理状态（由 `closed_at/due_on` 派生）、`pm_delivery` 签收（由 `delivered_at/signed_at` 派生）、`pm_handover` 接收（由 `accepted_at` 派生）、`pm_accept_item` 判断（由 `passed` 派生）。
- 记录列表/详情 18+18 项（059–094）：服务端按接口白名单筛选（非法筛选 `422 04_0xx_FILTER`）、keyset 游标分页（`limit` 1..=100，默认 20；非法游标 `400 04_0xx_CURSOR`）、`page.has_more/next_cursor`；金额/数量/比例字段以十进制字符串输出；详情逐对象鉴权，不存在或不可见统一 `404 04_0xx_HIDDEN`。

### 16.4 与合同衔接：履约待办、CT-05 与 CT-06 触发事实（A 口径）

1. **合同生效/履约待办触发立项**：合同生效已按 B3 S1 为每条标的生成 `ct_delivery_job`（`project`/`license`/`service`）。API-04-001 对生效合同的每个标的校验必须存在项目类待办（`action='project'`，免立项标的 `license/service` 返回 `409 04_001_START`），立项同事务将待办 `pending → running` 并登记项目经理为负责人；同一标的分阶段实施按项目分配数量累计（不超标的数量，补充协议按主合同归属，按 `ct_line.stable_key` 跨版本累计防超分）。全部相关项目（`accepted/archived`）的累计分配量达到标的数量后，合同项目类履约待办置 `done`（`outcome` 记录交付量满足）。**合同变更后标的映射（B3-S2-QA-04）**：`ct_line.stable_key` 为标的稳定键，S1 变更生效生成新版本时沿用同一 `stable_key`（新 UUID）；交付侧 `scoped_projects`、`complete_project_job_if_done`、`project_job_for_line`/`line_has_any_job` 与立项累计分配统一按 `stable_key` 解析 active 版本标的，`pm_scope`/`ct_delivery_job` 由迁移 0013 将既有引用修复至 active 版本对应标的；合同变更后 CT-06 验收/上线/里程碑触发与履约待办收口保持有效。重复立项请求由幂等键返回首响应快照。
2. **CT-05 首款/开工口径**：开工（SM0401-1-A02）前置条件为里程碑权重合计 = 1，且合同已生效或项目持有经审批的一次性提前开工批准（`early_approval_id` 绑定 `wf_instance.resource='ct_contract'/action='sm0302-3-a01'`，立项时经 `validate_approval` 校验复核人非申请人且具范围资格并一次性消费；`early_limit` 保存审批 `form_snapshot` 的风险/工时上限/截止日）。首款与收款条件按 A 口径**只写事实**：在 `pm_event`（`project_status_changed` 的 `facts`）记录合同效力状态/生效时间、`effective_rule` 是否要求首款、`ct_effect_basis` 已核验条件键、例外批准与工时上限、权重合计；不建 `fin_*` 应收/预收/核销、不确认商机成交与合同生效，相关金额校验归 B4。
3. **CT-06 节点触发应收事实（不建应收）**：按合同生效版本 `ct_version.payment_terms[].trigger` 归类（`生效/签约`→B3 生效期次；`上线/部署/launch`→上线节点；`验收/初验/终验/阶段/accept`→验收节点；`质保/warranty`→仅保留待触发事实不自动触发；其他/`试运行`→里程碑关键字）。节点达成时（A）上线：上线批次验证成功（`success`）；（B）验收：客户验收意见全部通过（`passed`）；（C）里程碑：节点确认达成且里程碑标题/编号匹配触发关键字。**多项目共用节点**：要求合同生效版本下全部未终止且存在有效分配标的的项目均满足对应节点（上线=都有成功上线批次；验收=都有已通过验收轮次；里程碑=都有匹配关键字的已达成里程碑），全部满足才写入合同 `ct_event`：
   - 触发事实：`event_key = ct_installment_trigger:{contract_id}:{version_id}:{installment}`、`kind='installment_trigger'`、`facts` 含合同/版本/期次/金额/触发条件/账期到期日/来源（`pm_deployment`/`pm_acceptance`/`pm_milestone`）/项目与节点编号；
   - 幂等通知：`ct_notify:installment:{contract_id}:{version_id}:{installment}`（`target=finance`）与合同负责人待办 `installment:{n}`（唯一键幂等）；
   - 通用节点事实：`ct_event.kind='delivery_node'`（`pm_node:milestone:{id}:reached`、`pm_node:acceptance:{id}:passed`、`pm_node:deployment:{id}:success`）与 `pm_event` 动态，供 B4 财务与审计追溯。
   - 撤销/回退：验收撤销（SM0415-1-A03）、里程碑撤销（SM0405-1-A02）、上线成功回退（SM0413-1-A05）对已触发分期写入 `ct_event.kind='installment_adjust'`（键 `ct_ia:{contract}:{version}:{n}:{reason}`）与 `ct_na:...` 财务通知，**不删除原触发事实、不直接改应收**；同一期次事件键唯一确保重复确认/重试不新增。
4. **需求/里程碑/上线与验收分离**：合同生效、收款、上线成功、里程碑达成均不自动等于项目验收通过；项目通过（A05）必须整体验收最新轮次通过且具备审批依据与结论，完成时间记 `completed_at`。

### 16.5 客户在线验收与变更确认（A 口径，UI-04-09/10/11）

- **门户准入与披露**：`GET /api/v1/portal/projects`、`GET /api/v1/portal/projects/{id}`、验收查看/确认、变更查看/确认统一要求客户身份域 + 企业成员启用 + 会话站点准入（`iam_member_site`）+ 当前企业在项目上的有效 `pm_member`（`member_id`，按 `starts_at/ends_at` 有效窗口）+ `pm_member.rights` 披露 scope（支持 `["progress","deliveries","acceptance","change"]`、`{"scopes":[...]}`、布尔键、`scope` 字符串，`*`/`all` 视为全部）。未披露的门户内容分别返回 `409 04_012_PROJECT_ACCESS`（列表）与 `422 04_013_PROJECT`；详情/验收/变更按契约错误码。客户只可见已发布进度（里程碑公开状态、开放验收的可见交付版本、待确认验收单），不返回内部工时、风险、成本、未发布动态。**受限账号列表分页（B3-S2-OBS-04）**：按 `(updated_at,id)` 游标分批扫描，跳过无 `progress` 披露项并继续补齐至 `limit` 或耗尽，不因前置不可见项提前返回空页/错误 `has_more`。
- **验收轮次**：发起验收（API-04-011）冻结交付版本清单（`manifest`）与授权验收人（仅在 `pm_member` 有效且 `iam_member` 启用、同客户企业的成员中，按与项目客户验收联系人匹配优先，且其 `rights` 披露 scope 含 `acceptance` 者冻结；无合格成员时 `reviewer_id=NULL`），将本轮交付版本置客户可见（`visible=true`），生成待判断验收明细；存在未决轮次拒绝（B3-S2-QA-01）。
- **客户逐项确认（API-04-014）**：必须 `If-Match` + 幂等键；校验当前轮次 `round_no` 与 `pending` 状态、逐项意见覆盖全部交付版本且无缺项/重复/越界（缺项或退回无原因 `422 04_014_INCOMPLETE`；轮次失效/越权/非指定验收人/未披露 `422 04_014_ROUND`）。**披露 scope 始终校验**：`portal_acceptance_view`/`portal_decide` 无论 `reviewer_id` 是否有值均要求 `scope_permits(rights,"acceptance")`，`reviewer_id` 仅追加“须为指定验收人”限制，命中不得跳过撤权/未披露校验（B3-S2-QA-01）。全部通过写 `passed` 并触发验收节点事实与 CT-06 收款节点评估；任一不通过必须填写退回原因，写 `returned`、为不通过项生成整改任务（`pm_task`，关联 `fix_task_id`），项目处于提验（`review`）时退回 `running`（SM0401-1-A04）并写对客动态；修复后重新提验另起轮次（保留原轮次结论）。**逾期不自动通过**：`due_on` 过期仍保持 `pending`，不因查询或时间推进自动置通过。
- **线下凭据双人复核联动**：验收记录存在线下凭据（`signed_file_id`）时，客户在线确认与员工整体通过（API-04-025）均强制要求 `verified_by` 非空、`verified_by ≠ 项目经理`、**复核人为在职员工且具备项目验收权限（启用 staff 账号 + 有效角色/账号规则含 `pm_acceptance` 或 `pm_project` acceptance/A05）**、凭据文件 `ready`（且 025 线下补签路径要求复核人 ≠ 当前确认人），缺失或越权一律拒绝（`422 04_014_ROUND` / `422 04_025_EVIDENCE` / `409 04_025_GUARD`）；线下补签通过由 025 同事务落 `passed`、写双人复核事件，并**同事务调用 `on_acceptance_passed`** 写 `pm_node:acceptance:{id}:passed`、CT-06 `installment_trigger`/`ct_notify:installment:...`/负责人 `desk_todo`（事件键幂等、不建 `fin_*`），与在线通过路径一致；撤销验收（SM0415-1-A03）写 `installment_adjust`/`ct_na:...` 调整事实并保留原 trigger（B3-S2-QA-02）。`reviewer_id` 为空时按 `pm_member.rights` 含 `acceptance` 复核。
- **项目变更门户（API-04-016/018）**：仅 `customer` 状态可确认/退回；确认更新变更状态为 `running` 并更新项目基线排期（`plan_end`），写入 `contract_change_pending` 事实（金额差额仍以生效合同变更为准，不直接改合同/应收）；退回必填原因并回到 `draft`；读取仅返回已送达客户的对客范围摘要与价差，不暴露内部估算与审批意见。

### 16.6 最小权限规则（170 条，显式动作清单，无 `*` 通配）

| 角色 | 项目交付权限（要点） | 范围 |
|---|---|---|
| `org_admin` | 仅 `pm_template` create/list/read/sm0404-1-a01/a02（模板配置）；无项目业务数据权限 | all_authorized |
| `sales` | `pm_project`/`pm_milestone`/`pm_delivery`/`pm_acceptance`/`pm_event` list/read（合同经办/协作人可查看授权项目进度）；不可写 | self_and_collab |
| `sales_manager` | 上述 5 类只读 + `pm_requirement`/`pm_change`/`pm_deployment` list/read（团队范围项目进度与复核范围） | self_and_subordinates |
| `project_service` | 项目全流程：`pm_project` create/list/read/update 与 10 类业务操作、A01/A02/A03/A06 管理动作；A05/A07/A08/A09 主管动作 `self_and_collab`（迁移 0013 收敛，服务端再按对象级校验：A05 项目经理/项目有效成员，A07/A08/A09–A13 项目经理/交付主管，非成员同角色 403）；`pm_milestone`/`pm_requirement`/`pm_task`（含 worklog/update）/`pm_change`/`pm_defect`/`pm_deployment` 业务与流转动作 self_and_collab；里程碑撤销/取消与验收撤销 all_authorized；18 类记录 list/read | self_and_collab / all_authorized |
| `finance` | `pm_project`/`pm_milestone`/`pm_delivery`/`pm_acceptance`/`pm_deployment`/`pm_event` list/read（读取节点依据） | all_authorized |
| `auditor` | 18 类 `pm_*` 记录 list/read（只读审计可见） | all_authorized |
| `customer_member` | `pm_project` portal_list/portal_read、`pm_acceptance` portal_read/portal_decide、`pm_change` portal_read/portal_decide（服务端按身份域、成员、站点与披露 scope 复核） | all_authorized |
| `site_operator` / `product_admin` | 无 `pm_*` 规则（默认无权限） | — |

- **交付主管对象范围（B3-S2-QA-03）**：`fill_pm_project_target` 将项目经理的上级管理链（`org_assignment.manager_id`，最多 10 层）与项目经理部门及祖先部门的在任负责人（`org_head`）纳入项目协作对象范围；服务端 `authorize_project_transition` 对 A05/A07/A08/A09–A13 做最终对象级校验，非项目经理/项目成员/交付主管的 `project_service` 越权返回 `403 FORBIDDEN`。
- **权限目录编号（B3-S2-OBS-02）**：`crates/core/src/permissions.rs` 中 `API-04-077`～`API-04-094`（含 `api.04.077`～`api.04.094`）统一为三位编号；因本分支不动 04 前端，`/api/v1/auth/me` 对这 18 个权限点额外输出旧两位编号别名（`API-04-77`～`API-04-94`）作兼容桥接，待 04 前端权限目录同步后移除。

### 16.7 测试与验证（真实 PostgreSQL 18 隔离库）

- 新增集成测试 `apps/api/tests/b3_project_integration.rs`（8 项，固定时钟 `2026-01-05T02:00:00Z`，每用例独立隔离库）：
  - `it_04_01_contract_bridge_project_lifecycle_ct06_triggers`：真实 B3 接口起草/签署/生效 100,000 元分期合同（一生效版本、一标的 2 套）→ 履约待办待立项；按合同立项领取待办、幂等重放同形、超分 `409 04_001_SCOPE_BALANCE`；里程碑权重超限 `422 04_002_WEIGHT`、缺 `If-Match` 428/旧版 412；编制计划/开工（CT-05 事实含合同状态/权重合计）、开工后资料冻结 `409 04_020_LOCKED`；任务负责人须属项目、跨项目依赖 `409 04_004_DEPENDENCY`、工时非法小时/超期 `422 04_005_HOURS` 与详情文本数值；任务开始/阻塞/解除/提交/退回/自验拒绝/验证完成；需求缺验收依据 `422 04_003_REQUIREMENT`、核准拆任务、转变更建草稿、拒绝；风险/缺陷（阻断缺陷禁止上线、修复须证据、复测人与责任人分离、重开/再通过）；两项目各自上线成功仅全部成功触发上线款一次；里程碑确认写节点事实、撤销需审批；交付版本文件就绪校验与替换递增 revision；发起验收冻结清单、未决轮次拒绝；客户逐项确认缺项/轮次错/428/412/退回无原因拒绝、合法退回生成整改任务并回退项目 `running`、重新提验轮次 2 通过；两项目验收全部通过后验收款仅触发一次（`ct_event` 金额/来源断言），重复验收拒绝且不新增事实；项目通过需审批（缺审批 `422 04_025_EVIDENCE`）、全部项目通过后履约待办置 `done`；移交与归档、重复归档 422；验收撤销需审批并写调整事实与财务通知且保留原触发事实。
  - `it_04_02_authz_isolation_idempotency_lists_details_field_policy`：纯 `org_admin` 无业务权限但可建/启停模板；其他项目经理 404 隐藏/列表为空/动作 403；销售/财务只读且写 403；跨主体立项 403；门户披露 scope 裁剪（未披露 deliveries/acceptance 不返回）、他企业成员空列表/422、员工 token 访问门户 403；资料修改幂等首响应快照、空字段 `04_020_EMPTY`、缺 If-Match 428/旧 412、任务补丁与单条 GET 不被静态路由遮蔽；列表筛选非法 `04_059_FILTER`、非法游标 `04_059_CURSOR`、limit 1 游标翻页；字段策略 `hidden` 移除与 `masked` 掩码。
  - `it_04_03_state_machines_guards_and_negatives`：无权重开工 409、里程碑取消后权重不足不可开工、补足开工；里程碑关键字“试运行”确认触发第 1 期一次；任务前置未完成拒绝开始、依赖已取消仍不满足、取消重排；变更无审批挂起 review→驳回→请求确认缺内审依据 `422 04_047_EVIDENCE`→内部调整（审批）更新基线→关闭（审批）→已关闭再申请 `422 04_045_STATE`；上线验证缺证据 `409 04_055_GUARD`、失败→回退；项目终止与重复终止 `422 04_029_STATE`。
  - `it_04_04_portal_acceptance_review_offline_dual_review_and_change`：未授权成员/同企业非项目成员/披露 scope 不足均 `422 04_017_ROUND`；无站点准入成员带站点登录 `403`；逾期仍 `pending` 不自动通过；线下凭据缺复核人/复核人为项目经理本人均 `422 04_014_ROUND`，独立复核人且证据有效可通过；变更 draft 不可见 `409 04_018_DISCLOSURE`、待客户可读对客摘要与价差、退回缺原因 422、退回→draft、再送审确认→running 并更新项目 `plan_end`、重复确认 `422 04_016_SCOPE`。
  - `it_04_05_ct05_early_start_approval_and_facts`：未生效合同无提前开工批准不可立项 `409 04_001_START`；已批准 `ct_contract/sm0302-3-a01` 一次消费、复用拒绝；例外批准与 `early_limit` 落库；开工写 CT-05 事实（合同 `pending`、首款要求、例外批准）且不确认成交、不建 `fin_*` 表。
  - `it_04_06_migration_rollback_preserves_b1_b2_b3`：回退演练移除 18 表/170 条 `pm_*` 规则，保留 B1/B2/B3 规则（含 `ct_*` 176 条、`cms_site` 13 条）与表，重新迁移恢复。
  - `it_04_07_s2_blockers_scope_offline_authz_pagination`（B3-S2-QA-01/02/03 负向与顺带项）：仅 `progress` 成员不得被冻结为验收人（`reviewer_id=NULL`）；强制写入仅 `progress` 的 reviewer 后查看/确认均 `422 04_017_ROUND`/`04_014_ROUND` 且不写节点/不触发分期；025 线下补签通过前后校验复核人非项目经理、在职且有项目验收权限（无权限角色/离职员工均 `422 04_025_EVIDENCE`），通过后 `pm_node`/`installment_trigger`/`ct_notify`/`desk_todo` 各 1 且无 `fin_*`，重复调用不新增；撤销验收写 `installment_adjust`+`ct_na` 且保留原 trigger；非成员同角色 `project_service` 对 A05/A07/A08/A09 均 `403`，交付主管（项目经理直属上级）A07/A08/A09 正向成功；受限客户账号门户列表 limit=1 越过前两条无 `progress` 项返回可见项并正确翻页；`/auth/me` 含 `API-04-077` 与兼容别名 `API-04-77`。
  - `it_04_08_contract_change_stable_key_ct06_and_job_done`（B3-S2-QA-04 回归）：真实合同补充协议（减价 1000 元）生效生成 v2 新 `ct_line` UUID 且保持同一 `stable_key`；迁移 0013 重复执行幂等并将既有 `pm_scope`/`ct_delivery_job` 指向 active 版本对应标的；回到旧引用后项目验收通过仍按 `stable_key` 在 v2 写验收节点、触发第 3 期验收分期一次（金额 15000.00、来源 `pm_acceptance`）+ `ct_notify` + 待办，并将合同项目类履约待办置 `done`。
- 更新 `apps/api/tests/b1_integration.rs` 的 `it_15_04_migration_separation_audit_rollback`：回退顺序增加 0012（`pm_*`）先于 0011（`ct_*`）的演练，断言 18 表与 170 条 `pm_*` 规则移除、非 `pm_*` 规则数量不变，再执行既有 B3/B2/B1 回退与重新迁移。
- 新增单元测试：`hope-delivery` 3 项（项目号规则、阻断严重度、状态机边）、`hope-contract` 新增 `pm_link` 2 项（触发归类、账期到期日北京时间+账期）；`hope-core` 权限目录唯一性测试自动覆盖 94 个新增 `API-04-xxx`。
- 本地门禁结果（整改提交 `2a3525c`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --workspace --all-features -- --test-threads=4` 全绿；测试口径：Rust 单元 36（core 15 + contract 10 + crm 5 + iam 2 + settings 1 + delivery 3）+ 集成 41（b1 8 + b2 19 + b3 6 + b3_project 8）= **77 项**；迁移 14 个文件两次幂等与账号分离检查通过；`python3 scripts/ci/check_docs.py` 与需求归档 `sha256sum -c` 通过。CI 四任务结果见 `docs/PROGRESS.md` 与交付汇报。

### 16.8 契约差异与未决口径登记（B3-D-17～B3-D-30）

| 编号 | 事项 | 依据/冲突 | 保守处理 | 影响/后续 |
|---|---|---|---|---|
| B3-D-17 | 5 个跨批标的外键表尚未建立（`svc_ticket`/`asset_env`/`pr_release`/`asset_instance`/`svc_group`） | 数据库详细设计 04.06/04.13/04.16 要求物理外键；B3 S3/B4 才建表 | `pm_requirement.ticket_id`、`pm_deployment.env_id/release_id`、`pm_handover.asset_id/group_id` 保留 UUID 列与索引，不建外键（表已建全 18 张） | B3 S3/B4 建表后追加外键；当前接口对 `group_id` 仅校验非空 |
| B3-D-18 | `pm_member` 无写接口 | 94 项接口未含成员维护；UI-04-01/09 需成员与客户授权 | 立项自动创建项目经理员工成员；客户成员披露 scope（`pm_member.rights`）与项目成员以数据夹具/运维写入，门户严格按有效成员与 scope 复核 | 后续批次补成员维护动作；不阻塞立项、门户验收与隔离验证 |
| B3-D-19 | 线下验收凭据无上传/复核端点 | 02 正式需求 §2.4「项目经理上传凭证、另一名有权限人员复核」；94 项接口未列签署/复核接口 | A 口径（S2 阻断整改后）：验收记录含 `signed_file_id` 时，客户在线确认（014）与整体通过（025）强制双人复核（`verified_by` 非空、非项目经理、**在职且具项目验收权限**、文件 `ready`，025 补签另要求复核人≠当前确认人），缺复核或越权一律拒绝；线下补签由 025 同事务落 `passed`、写事件并触发验收节点/CT-06 | 后续补上传/复核 API 与凭证归档；当前凭证通过数据夹具/后续模块落库 |
| B3-D-20 | 售后移交接收（SM0416-1-A01）无独立接口 | 94 项接口仅 API-04-015 登记移交 | 015 校验材料文件 `ready` 后同事务记录接收人=经办人、接收时间=当前时间（派生 receipt=accepted）；归档（026）校验移交完成且阻断缺陷关闭 | 后续如需 pending 接收流再补接收动作；当前不阻断归档 |
| B3-D-21 | 工时确认/计费（SM0409-1）与风险解除/到期巡检（SM0410-1）无独立 API | 94 项接口未列工时审核、风险解除与到期任务 | 派生视图：工时 settlement 按 `approved_by/billable` 计算，风险 resolution 按 `closed_at/due_on` 计算；本批仅登记工时/风险，不自动确认计费、不自动解除风险 | B4 按量结算/巡检 Worker 读取派生状态并补动作；内部工时不直接形成应收 |
| B3-D-22 | 交付签收（SM0414-1-A02）无独立接口 | 94 项接口未列客户签收 | 登记交付版本即记 `delivered_at`（SM0414-1-A01），客户可见由发起验收时开放（`visible=true`）；`signed_at` 保留待后续签收接口，验收与签收分离 | 后续补客户签收与历史证据留存；不把签收等同验收 |
| B3-D-23 | 审批消费策略（延续 B3-D-01） | 矩阵中“校验审批依据/审批通过/按原单审批条件/发起审批”与 B3 无审批创建接口 | 需“校验审批依据/审批通过/按原单”的动作用 `validate_approval` 要求绑定 `wf_instance`（resource/object/action/当前行版本）、复核人非申请人且具范围、一次性消费；缺审批 `422 04_0xx_EVIDENCE`（项目通过/暂停、里程碑撤销/取消、需求核准、变更内部调整/确认/关闭、上线部署、验收撤销）。变更申请（045）无审批可进入 `review` 挂起待 B5；请求客户确认（047）须已有内审记录或携带绑定审批；变更驳回（046）可仅凭理由。`reviewer_can_review` 对 `pm_*` 资源增加 `list/read` 范围兜底作为复核资格 | B5 审批中心提供创建/决定接口后改为真实审批流驱动 |
| B3-D-24 | 项目通过（025）与客户在线通过的关系 | 02 正式需求 §2.4「合同生效、收款、上线均不自动等于验收通过」「未回款余额在归档时提示」 | 客户在线全部通过只落验收轮次 `passed` 并写节点/触发事实，不自动把项目置 `accepted`；项目须再经 025（审批依据+结论+整体验收核准/线下双人复核）置 `accepted`，A06 归档须移交且无阻断缺陷遗留 | 前端/05 按“验收通过→项目通过→归档”顺序验证；逾期不自动通过 |
| B3-D-25 | CT-06 分期触发归类与多项目共用节点 | SRS §19.1、02 正式需求 §2.5「多个项目共用同一节点默认全部满足才通知财务，每节点只更新一次」；`fin_*` 属 B4 | 按生效版本 `payment_terms.trigger` 归类（生效 B3 已处理；上线=成功上线批次；验收=已通过验收；质保=仅待触发不自动；其他/试运行=里程碑关键字）。同一合同全部未终止且有效分配标的项目均满足才写 `ct_installment_trigger:{contract}:{version}:{n}` + `ct_notify:installment:...` + 财务/负责人待办；不建应收。撤销/回退写 `ct_ia:...` 调整事实 + `ct_na:...` 通知，不删原事实 | B4 财务按事实生成应收、净核销与调整；质保到期由 B4/B6 到期事件触发；每期只触发一次由唯一事件键保证 |
| B3-D-26 | CT-05 开工与首款口径 | 02 正式需求 §2.1「已满足启动条件才实施；未满足可准备计划，启动须例外批准并留依据」；`fin_claim` 属 B4 | 开工要求权重合计=1 且合同生效或持有经一次性消费的 `ct_contract/sm0302-3-a01` 提前开工批准（`early_limit` 存审批快照）；首款要求、`ct_effect_basis` 条件、例外批准与工时上限仅写入 `pm_event` 事实；不建应收/预收、不校验财务余额、不确认商机成交 | B4 财务核销/预收余额接入后按 A 口径补强；当前提前开工不提前确认成交 |
| B3-D-27 | 按合同立项与履约待办联动 | 02 正式需求 §2.1「合同生效后按交付明细生成待立项事项；无需项目的标准授权/服务续费可直接办理」 | 生效合同按标的校验 `ct_delivery_job(action='project')` 存在并 `pending→running`（owner=项目经理），仅 `license/service` 待办标的拒绝 `409 04_001_START`；未生效合同凭提前批准立项不校验待办；全部相关项目 `accepted/archived` 累计分配量≥标的数量时置 `done` | 授权/服务免立项办理与免立项原因记录属 B4/B6 资产与工单；不扩本批接口 |
| B3-D-28 | 项目变更商业条款与合同变更联动 | 02 正式需求 §2.3「改变价格、交期或合同范围先内部审批与客户确认，需要补充协议待生效后更新基准」；API-04-007 未收 `contract_change_id` | 变更基线只由服务端冻结并更新排期（`plan_end`）；`delta≠0` 确认/关闭时写 `contract_change_pending` 事实、不改合同金额；合同差额/补充协议继续走 B3 合同变更（030）执行 | 后续可在变更接口补 `contract_change_id` 绑定；B4 以合同变更生效差额为准 |
| B3-D-29 | 字段级裁剪与门户返回 | 沿用 B3-D-16 与 B2 字段权限修复 | `pm_*` 列表/详情与门户读取统一执行 `field_modes` 顶层 full/masked/hidden 与敏感键默认掩码；金额/数量/比例文本输出；门户先按披露 scope 裁剪再叠加账号规则；门户验收/变更视图额外返回 `row_version`（用于 ETag/If-Match） | 前端按 B3 相同字段策略对接；无需新增迁移 |
| B3-D-30 | 节点事实与未列接口能力 | 任务要求里程碑与验收节点写触发事实；94 项接口未含项目动态发布、工时审核、风险解除、交付签收、线下凭据上传等 | 里程碑/验收/上线写 `ct_event.kind='delivery_node'` + `pm_event` +（匹配时）分期触发事实；未列动作不伪造接口，登记后续批次；立项/流转/验收/门户全部同事务审计脱敏 | 后续批次按 02/数据库设计补齐动作；不在本批宣称 §19 全部通过（工单/财务/资产仍属 S3/B4） |

### 16.9 已知边界与后续批次

- B3 S2 仅模块 04 项目交付后端与契约（18 表/94 接口/11 页服务端能力）；模块 05 工单与 §19 端到端验收属 B3 S3；应收/到账/核销/开票/对账/提成/资产（模块 06/07/08）属 B4；审批中心（模块 10）属 B5；`pm_member` 写入口、工时审核、风险解除、交付签收、线下凭据上传复核与项目动态发布接口登记后续批次；前端（`apps/admin-web`、`apps/web`）未改动，由 04 按本契约对接。

### 16.10 S2 独立验收阻断整改（分支 `b3/project-fix`，自 `b3/project-frontend` `5fe2b50` 新建）

> 依据：`docs/QUALITY.md` §17.3（B3-S2-QA-01～04）与 §17.5（B3-S2-OBS-02/03/04）；只改后端、迁移、脚本与文档，未改前端页面；不合并 main、不打 tag、不部署；S2 保持「待验收」。

| 阻断/观察 | 修复位置 | 行为与验证 |
|---|---|---|
| B3-S2-QA-01 验收披露 scope 绕过 | `crates/delivery/src/service.rs` `create_acceptance`；`crates/delivery/src/portal.rs` `portal_acceptance_view`/`portal_decide` | 验收人候选仅从 `pm_member.rights` 含 `acceptance` 的启用成员冻结（否则 `NULL`）；门户查看/确认始终校验 `scope_permits(rights,"acceptance")`，`reviewer_id` 仅附加限制；`it_04_07` 负向：仅 progress 成员冻结→查看/确认 `422 04_017_ROUND`/`04_014_ROUND` 且不写节点/不触发分期 |
| B3-S2-QA-02 025 线下补签不写节点/不触发 CT-06 | `crates/delivery/src/service.rs` `transition_project` A05 `passed`/`pending` 分支调用 `on_acceptance_passed`；`verifier_eligible`；`portal_decide` 同步复核资格 | 线下补签通过同事务写 `pm_node:acceptance:*:passed`、`ct_installment_trigger`、`ct_notify:installment`、负责人待办（幂等、无 `fin_*`）；撤销 `transition_acceptance` 写 `installment_adjust`/`ct_na` 不删原 trigger；`it_04_07` 覆盖正向/重复/撤销与复核人无权限/离职拒绝 |
| B3-S2-QA-03 A05/A07/A08/A09 跨项目越权 | `migrations/20261225001300_b3_s2_fix.sql`（规则收敛 `self_and_collab`）；`crates/delivery/src/service.rs` `authorize_project_transition`/`is_project_supervisor`；`crates/iam/src/service.rs` `fill_pm_project_target` 纳入交付主管协作范围 | A05 限项目经理/项目有效成员；A07/A08/A09–A13 限项目经理/交付主管（上级管理链或部门在任负责人）；`it_04_07` 负向非成员同角色四动作均 403、主管正向 A07/A08/A09 成功 |
| B3-S2-QA-04 合同变更后标的断链 | `migrations/20261225001300_b3_s2_fix.sql`（既有 `pm_scope`/`ct_delivery_job` 按 `stable_key` 指向 active 版本）；`crates/delivery/src/service.rs` `scoped_projects`；`crates/contract/src/pm_link.rs` `complete_project_job_if_done`/`project_job_for_line`/`line_has_any_job`；`create_project` 累计分配 | `ct_line.stable_key`（0011 既有）在变更生成新版本时沿用；全部按稳定键解析；`it_04_08` 覆盖变更 v2（新 UUID 同 `stable_key`）、迁移 0013 幂等修复、回到旧引用仍触发 CT-06 验收款一次且履约待办 `done` |
| B3-S2-OBS-02 权限目录编号 | `crates/core/src/permissions.rs`；`crates/iam/src/service.rs` `me_view` | `API-04-077`～`API-04-094` 与 `api.04.077`～`api.04.094` 统一三位；`/auth/me` 暂输出旧两位别名兼容未改 04 前端；单元测试断言新编号存在、旧两位不存在 |
| B3-S2-OBS-03 线下复核人权限/在职 | `crates/delivery/src/service.rs` `verifier_eligible`；`portal.rs`/`service.rs` 调用 | 复核人须在职（`org_employee.state='active'`）且有效 staff 账号/角色规则具项目验收权限；`it_04_04`/`it_04_07` 负向覆盖 |
| B3-S2-OBS-04 门户列表提前截断 | `crates/delivery/src/portal.rs` `portal_list` | 游标分批扫描 + 循环补齐至 `limit` 或耗尽；`it_04_07` 覆盖前置两条不可见时 limit=1 仍返回可见项并正确翻页 |

- 迁移回退：`scripts/db/b3_s2_fix_rollback.sql`（仅 0013：恢复 A05/A07/A08/A09 为 `all_authorized` 并移除 0013 SQLx 记录，不删业务数据）；`scripts/db/b3_project_rollback.sql` 已纳入移除 0013 记录。`it_04_06` 回退/重迁移演练通过（18 表/170 规则）。
- 验收状态：实现与本地测试完成（Rust 77 项全绿、迁移 14 文件两次幂等、账号分离 `violations=0`）；`docs/PROGRESS.md` 的 S2 保持「待验收」，待 05 独立复验与 CI 四任务证据确认。

### 16.11 S2 前端复跑适配：三位权限目录、真实错误码与阻断断言（分支 `b3/project-frontend`）

> 范围：04 前端按已批准复跑任务将 `origin/b3/project-frontend`（`5fe2b50`）合并 `origin/b3/project-fix`（`03435fb`，含 0013 迁移与 QA-01～04 修复）；不合并 main、不打 tag、不部署、不修改后端代码与迁移；S2 在 `docs/PROGRESS.md` 保持「待验收」。`docs/QUALITY.md` 归 05 维护，本项不改。

| 适配项 | 代码落点 | 契约与行为 |
|---|---|---|
| 权限编号统一三位 | `apps/admin-web/src/lib/permissions.ts`、`projectPermissions.ts`、`composables/p4Project.ts`、`components/p4/P4ProjectBar.vue` 及各详情读权限页面 | 目录只登记 `API-04-077`～`API-04-094`（对应 `api.04.077`～`api.04.094`），不登记任何两位目录键；`hasPermission` 仅把后端 `/auth/me` 过渡兼容下发的非三位两位形式（实测含 `API-04-59`～`76` 与 `API-04-77`～`94` 等）按序号归一到三位目录键（三位主键、旧别名映射同一权限点，未授权仍 fail-closed，不做跨权限或空值放行）；菜单裁剪、路由守卫、详情读门禁与按钮提示统一引用三位编号。列表权限 `API-04-059/073` 不替代详情读权限 `077` |
| 真实错误码界面展示 | `apps/admin-web/src/lib/projectLogic.ts`（`describeProjectError`、`OFFLINE_DUAL_REVIEW_NOTE`）；`apps/web/shared/utils/project-portal.ts`（`portalProjectErrorCopy`、`PORTAL_ACCEPTANCE_DUAL_NOTE`） | 错误详情统一拼接服务端真实 HTTP 状态与 `code`（保留后端 `message`），不再硬编码 409/422 或在 `msg` 存在时丢弃 `code`；覆盖线下复核人无权限/离职 `422 04_025_EVIDENCE`、门户确认 `422 04_014_ROUND`、轮次查看 `422 04_017_ROUND`、403 `FORBIDDEN`、游标 `400 04_012_CURSOR`、筛选 `04_012_FILTER`、站点准入 `409 04_012_PROJECT_ACCESS`；双人复核文案同步“在职且具项目验收权限，025 另要求复核人非当前确认人” |
| S2 九场景增强与证据字段 | `apps/admin-web/scripts/e2e-b3-project.mjs`、`e2e-b3-project-helpers.mjs`、`e2e-b3-helpers.mjs`、`e2e-b3.mjs` | 场景总数保持 S2 9 / S1 13，断言在 S01（`/auth/me` 三位与页面无两位文案）、S03（仅 059 账号菜单/路由/零详情请求对照、受限成员分页补齐、游标 400 与门户权限失效 403 真实码 UI）、S07（QA-01 仅 progress 不冻结且查看/确认拒绝；QA-02 复核人无权限/离职 025 UI `04_025_EVIDENCE` 与门户 `04_014_ROUND`、025 通过四类事实各 1、防重放、撤销调整）、S09（QA-03 非成员 project_service A05/A07/A08/A09 全 403 零业务效果；QA-04 合同变更 v2 后按 `stable_key` 触发分期与收口 `ct_delivery_job`）内扩充。两个 `e2e-results.json` 均记录 `gitCommit` 与 `gitDirty` 及 `summary.assertions`；脚本仓库根由 `import.meta.url` 推导（或 `*_REPO_ROOT` 覆盖），无硬编码工作区路径；门户游标界面断言仅改写真实请求 query 中的 `cursor` 参数后交由真实 Nuxt BFF 与 `hope-api` 处理，不模拟响应 |

- 回滚：本轮仅前端代码、测试、E2E 脚本与文档变更，无数据库结构或规则变更；代码回退按前端提交逆序 `git revert` 即可，数据库回退仍按 §16.10 `scripts/db/b3_s2_fix_rollback.sql` 单独审批执行。

### 16.12 S2 验收收口、分支文档同步与非阻断观察（2026-12-25）

- **验收结论**：05 第二轮独立复验通过（[docs/QUALITY.md](QUALITY.md) §18；验收人 05，验收日期 2026-12-25；复验提交 `4975ea3`；CI 运行 `51751029496`（`1467c65`）与 `51752579861`（`c9a5c65`）四任务均 `success`）。`docs/PROGRESS.md` 的 S2 后端与 S2 前端两行由「待验收」转「已验收」；B3 批次整体为「进行中」，S3（模块 05 工单管理及 §19 剩余验收）未开始。测试规模：Rust **77** 项、admin **212** 项、web **175** 项、S2 真实浏览器 E2E **9 场景 226 断言**、S1 回归 **13 场景 223 断言**。
- **分支文档同步**：`b3/project` 与 `b3/product` 以仅文档提交同步 `docs/`（含补齐 `docs/PRODUCT.md`、并入 `b3/project-fix` 的阻断整改记录与本 §16.10、`PROGRESS`、`QUALITY §17/§18`、追踪矩阵），不重写代码历史、不做无意义合并；跨分支缺失/不齐的本地文件引用统一保留为路径文本，确保三分支 `docs/` 完全一致且文档基线链接校验通过；不改动 05 的 `QUALITY.md` 记录内容。
- **非阻断观察（留待后续）**：
  - **B3-S2-OBS-01（文档）**：`docs/PRODUCT.md` 仍缺模块 04 S2 的 3.5/5.x/6.x 补充（UI-04 页面清单、SM04 动作码、§19 S2 验收场景），由 **02** 补档；不阻断 S2 验收。
  - **SM0401-1 口径差异**：A01/A02/A03/A06 矩阵角色为「经理」，现权限规则 `self_and_collab` 允许项目成员（协作范围内、不跨项目）；A05 已按「验收人」允许项目成员/项目经理。该口径留待**下一批**与产品确认是否进一步收敛到经理/指定验收人。

### 16.13 B3 S2 最小补丁批次（分支 `b3/project-patch`，A 口径）

> 范围：自 `origin/b3/project-frontend` 最新提交新建 `b3/project-patch`，落实负责人批准的 S2 验收与复验遗留最小补丁（P0-3 A 范围子集：防死锁、`ended` 门禁与变更 `ends_on`、查询字段/脱敏/分页、成员与披露 scope 维护接口）：风险误录解除与留痕、`severity` 受控枚举、`ended` 项目拒绝客户在线查看/确认轮次、变更 `ends_on` 回传替换旧交期、S2 缺失响应字段与受限列表分页、成员与披露 scope 正式接口。未纳入本批的 `013` 变更可发现/展示字段、项目状态历史接口、计划修正最小接口（P0-3 A 第 ⑤ 组）与 B4 遗留按 D-016 继续排队；不合并 main、不打 tag、不部署；不改动 S1/S3 已通过验收结论。

#### 16.13.1 契约与行为增量

| 项 | 端点/对象 | 契约与行为 |
|---|---|---|
| 风险误录解除 | `POST /api/v1/staff/actions/pm-risk/{id}/{action}`（`sm0410-1-a02` 未逾期 / `sm0410-1-a03` 逾期） | 服务端按 `due_on` 与北京时间当日派生 open/overdue；写 `closed_at`、`closed_by`、`resolution_note`（`ActionReq.reason` 1～1000 字，必填处置结论）、`row_version+1`；已关闭重复解除 `422 04_006_STATE`；动作编码未知同码；项目 `archived/ended` `409 04_006_GUARD`；操作资格限风险责任人、项目经理或交付主管（其余 `403 FORBIDDEN`）；同事务写 `pm_event(kind=risk_closed)` 与 `sys_audit(pm_risk.sm0410-1-a02/a03)`；解除后不再计入 A03 阻断风险；响应 `{id,status:"closed",closed_at,closed_by,resolution_note,row_version,action_code,history_id}` |
| 严重度受控枚举 | `POST .../risks`（API-04-006）、`POST .../defects`（API-04-008） | `severity` 仅接受受控枚举：阻断级 `blocker/block/critical/fatal/stop/p0/阻断/致命/严重`；非阻断级 `high/major/medium/normal/low/minor/info/高/中/低/一般/提示`；未知值拒绝 `422 04_006_SEVERITY` / `04_008_SEVERITY`；`is_blocking` 改为白名单判定，`high`/`高` 保持既有非阻断口径 |
| `ended` 后门户轮次 | `GET /api/v1/portal/acceptances/{id}`（017）、`POST .../decision`（014） | 读取项目 `status`；`ended` 项目返回 `422 04_017_ROUND`“项目已终止，验收轮次不可见” / `422 04_014_ROUND`“项目已终止，验收轮次不可确认”，不写轮次/明细/整改任务/事件；`draft` 仍按轮次不可见/失效；`029` 终止（A09～A13）时统计 `pending_acceptances` 并在事件 `changes` 写 `pending_acceptances` 与 `pending_acceptance_warning`（存在未决轮次时提示） |
| 变更交期 `ends_on` | `GET /api/v1/portal/project-changes/{id}`（018）、`POST .../decision`（016）、A05/A06 门户确认/退回 | `018` 新增 `ends_on`（`after_spec` 新交期）、`original_ends_on`（`before_spec` 原交期/项目 `plan_end`）、`plan_end`（项目当前交期）、`milestones`（公开里程碑调整摘要：仅 `id/code/title/due_on/result`，过滤项目归属）；`016` 确认时以 `ends_on` 更新 `pm_project.plan_end` 替换旧交期（`plan_end_from/plan_end_to/plan_end_replaced` 写入审计/事件基线），响应新增 `ends_on/previous_plan_end/plan_end/plan_end_replaced`；退回不替换交期 |
| 成员与披露 scope 维护 | `POST /api/v1/staff/projects/{id}/members`、`PATCH|DELETE /api/v1/staff/projects/{project_id}/members/{id}` | 鉴权沿用既有 `ScopeSpec` 规则口径：`pm_project/member`（`self_and_collab`，仅 `project_service` 种子），服务端再限项目经理或交付主管（其余 403）；员工成员传 `employee_id`（`role` 默认 `member`，`rights` 由服务端模板写 `{"scopes":["all"],"source":"manual"}`，禁止手传 scope）；客户披露成员传 `member_id`（须本项目客户且有效启用，`role` 默认 `client`，仅接受 `progress/deliveries/acceptance/change` 受控 scope，允许 `scopes` 数组或四布尔开关二选一，禁止 `all/*`），`rights={"scopes":[规范顺序]}`；重复有效成员 `409 04_061_DUPLICATE`；`PATCH` 改角色/披露 scope/`ends_at`（无变化 `422 04_061_EMPTY`）；`DELETE` 物理移除成员记录（审计保留前后快照）；均要求 `If-Match`（缺 428/旧 412）、幂等首响应快照、写 `sys_audit` 与 `pm_event(member_added/updated/removed)`；权限目录新增 `API-04-095/096`（风险解除 A02/A03）与 `API-04-097`（成员维护） |

#### 16.13.2 缺失响应字段与列表分页

- `crates/delivery/src/query.rs` 补齐业务已存字段：`059` 列表 `manager_id/plan_start/plan_end` 与详情 `target/early_limit`；`pm_scope` `quantity/scope/released_at`；`pm_member` `member_id/role/rights/starts_at/ends_at` 与 `employee_name`/`member_name`（按 `rights` 可见时派生四 scope 布尔）；`pm_template` `spec`；`pm_milestone` `criteria` 等；`pm_requirement` `detail/criteria/reason`；`pm_task` 列表 `owner_id/planned_hours/progress/start_on`；`pm_worklog` `worked_on/hours/content/approved_by/billable`；`pm_risk` `severity/owner_id/description/mitigation/closed_by/resolution_note`；`pm_change` `before_spec/after_spec/delta`；`pm_defect` `found_version/environment/detail/severity/...`；`pm_deployment` `checklist/rollback_plan/...`；`pm_acceptance` `manifest/comment/requested_at/...`；`pm_event` `body/published/happened_at`（详情 `body/changes`）；`pm_accept_item` `passed/issue/fix_task_id`。
- `pm_event` 列表/详情返回前对 `body`、`changes` 统一经 `hope_core::redacted_value` 脱敏（手机号/邮箱/密钥等不落明文输出）；`pm_member` 的 `scopes` 仅在 `rights` 通过字段策略后仍可见时派生，避免绕过 `field_modes` 隐藏。
- 受限账号列表分页改为游标分批扫描循环补齐：按 `(updated_at,id)` 降序每批 `max(limit+1,50)`，逐行加载目标与鉴权、跳过不可见对象，直至可见项达 `limit` 或耗尽；`has_more`/`next_cursor` 以最后可见项为界，避免首批不足、空页或重复/漏项。

#### 16.13.3 迁移与回退

- 新建 `migrations/20261225001500_b3_project_patch.sql`：`pm_risk` 增加 `closed_by uuid REFERENCES org_employee(id)`、`resolution_note text`；为 `project_service` 种子 8 条最小权限规则：`pm_risk` 的 `sm0410-1-a02`/`sm0410-1-a03`（`all_authorized`，服务端再做对象级资格）、`pm_project` 的 `member`、`sm0401-1-a04`、`sm0401-1-a10`～`a13`（`self_and_collab`）；不改写 0012/0013 既有迁移与数据。
- 回退 `scripts/db/b3_project_patch_rollback.sql`：按精确条件删除 0015 新增 8 条规则与 `pm_risk` 两列并移除 0015 SQLx 记录，不触碰 0012/0013 及其他批次；`scripts/db/b3_project_rollback.sql` 已纳入 `20261225001500` 记录清理，重迁移可恢复 0015（含列与规则）。回退会丢失 `closed_by/resolution_note` 列数据，审计与 `pm_event` 仍保留；生产回退须逐次另批。
- 迁移规模：共 15 个迁移文件；本地真实 PostgreSQL 18 两次 `hope-migrate migrate` 幂等、`check-separation` 输出 `violations=0`。

#### 16.13.4 测试与门禁

- 新增集成测试 `apps/api/tests/b3_project_integration.rs::it_04_09_s2_patch_risk_member_change_fields_pagination`：覆盖风险受控枚举/阻断盘点/越权解除/解除留痕/重复解除、项目与风险字段补齐、成员增改删与越权/重复/`all` 拒绝、`018`/`016` 交期回传替换旧交期、`ended` 后 `017`/`014` 拒绝且结论保持 pending、终止未决轮次提示、事件脱敏、受限账号分页跨不可见前置记录补齐与游标翻页。
- 扩展 `it_04_04` 断言 `018` 的 `ends_on/original_ends_on/plan_end/milestones` 与 `016` 退回不替换/确认替换旧交期响应；扩展 `it_04_06` 演练 0015 回退与重迁移（规则 178→170→178、风险两列 2→0→2）；`it_15_04` 规则数口径同步 178。
- 本地门禁（真实 PostgreSQL 18 隔离库）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --workspace --all-features -- --test-threads=4` 全绿；Rust **78** 项（单元 36 + 集成 42：b1 8 / b2 19 / b3 6 / b3_project 9）。实现提交 `813dd7d`；CI 运行 `51808212626` 四任务全部 `success`（文档与基线检查、探测业务目录、Rust、Node）。`docs/PROGRESS.md` 新增 S2 最小补丁后端行置「待验收」，S1/S2/S3 既有验收结论不变。

## 17 B3 批次 S3：模块 05 工单管理（后端与契约，分支 `b3/ticket`）

> 分支：`b3/ticket`（自 `origin/b3/project-frontend` `5b342a9` 新建；迁移自 0014 起只追加；不合并 main、不打 tag、不部署、不改前端）。
> 依据：02 正式需求 §3、SRS §19；数据库详细设计 05.01–05.19 与 SM0501-1/SM0503-1/SM0504-1/SM0505-1/SM0506-1/SM0508-1/SM0513-1/SM0517-1；API 接口详细设计模块 05（API-05-001～API-05-079）；系统页面及交互详细设计 UI-05-01～12（客户门户 UI-05-01～03，员工端 UI-05-04～12）；跨模块衔接规则契约清单 CT-02/CT-08/CT-09/CT-10/CT-13；专项操作权限与状态机矩阵 G03；跨模块业务一致性检查报告。
> 口径：沿用负责人批准的 A 口径（工单权益不建跨批 `svc_right`/`svc_right_entry` 表，按有效合同标的 `ct_line` 扣次并留痕；标准工作日 09:00–18:00 分优先级计时，合同服务日历优先）；与正式需求冲突处以正式需求为准并登记未决口径。

### 17.1 工程结构

- 新增 crate `crates/ticket`（`hope-ticket`）：`lib.rs`（工单号 `GD-YYYYMMDD-XXXXXX` 按北京时间、金额十进制解析与精度校验、凭据检测、审计脱敏 `redacted_value`/`redact_text`/`sanitize_summary`）、`models.rs`（请求 DTO）、`state.rs`（SM0501-1/SM0503-1/SM0504-1/SM0505-1/SM0506-1/SM0508-1/SM0513-1/SM0517-1 状态机与优先级映射）、`service.rs`（工单创建/核权/分派/沟通/优先级/发送与接收/时钟维护/审计与待办）、`ops.rs`（工时/远程授权/收费确认/解决方案/客户反馈/重开/评价/收费拟定）、`defs.rs`（服务组/分类/故障事件/工单/分派/商务确认流转与回访回调）、`query.rs`（19 类记录服务端筛选、游标分页、详情与字段策略裁剪）、`portal.rs`（客户门户列表/详情与披露 scope 复核）、`sla.rs`（日历、分优先级规则、合同服务条款解析、工作日加时/区间/自动关闭期限）、`worker.rs`（自动关闭、提前 1 工作日提醒、SLA 80% 预警与超时升级）。
- `apps/api/src/handlers/ticket.rs`：API-05-001～079 处理器（业务操作 18、建档配置 4、资料维护 1、人工流转 18、门户读写与员工写）。所有写操作统一 `Idempotency-Key` 首响应快照、`If-Match`（缺失 428 `VERSION_REQUIRED`、旧版 412 `STALE_VERSION`）、逐对象鉴权（子对象写按子资源权限点并继承工单主体/客户/站点/协作范围）、同事务脱敏审计；状态动作按接口文档错误码返回（422 状态/凭据，409 守卫）。
- `apps/api/src/routes.rs` 挂载 `/api/v1/portal/tickets*`、`/api/v1/staff/tickets*`、`/api/v1/staff/definitions/svc-*`、`/api/v1/staff/records/svc-*`、`/api/v1/staff/actions/svc-*/{id}/{action}`、`/api/v1/staff/ratings/{id}/callback`；`apps/api/src/handlers/records.rs` 将 19 个 `svc-*` 资源转交 `hope_ticket::query`（`05_0xx_FILTER/CURSOR/HIDDEN`、`page` 结构）；`apps/api/src/handlers/mod.rs` 登记 19 类 `row_version`。
- `apps/worker/src/main.rs` 主循环接入 `hope_ticket::worker::run_ticket_worker(&pool, now)`（自动关闭、提前提醒、80% 预警与超时升级；幂等、可重入、失败可重试）。
- `crates/core/src/permissions.rs` 登记 79 个 `API-05-xxx` 权限点；`crates/core/src/authz.rs` 将 `svc_*` 与 `crm_*`/`ct_*`/`pm_*` 同为业务对象（主体硬隔离 + 规则数据范围，客户门户由门户与子对象接口复核）；`crates/iam/src/service.rs` 的 `load_target`/`table_for_resource` 增加 19 类 `svc_*` 目标范围解析（客户/站点/主办/组/协办/提交人，配置对象共享可见，`entity_id` 取最新核权合同或客户最近合同）。

### 17.2 迁移与回退

- 迁移 `migrations/20261225001400_b3_ticket.sql`（只追加）：19 张 `svc_*` 表（字段、唯一性、索引、外键与 CHECK 按 05.01–05.19；跨批对象 `svc_scope.release_id/asset_id/env_id/right_id`、`svc_remote.env_id`、`svc_solution.release_id`、`svc_transition.history_id` 保留 UUID 列与索引不建物理外键）+ 标准日历种子 `sys_calendar(code='svc-standard', revision=1, Asia/Shanghai 周一至周五 09:00–18:00)` + 4 条 `svc_sla_rule`（standard rev1：P1 15/240、P2 30/480、P3 120/1080、P4 240/2700 分钟，`allow_pause=false`，`warn_rate=0.8`）+ 148 条 `svc_*` 最小权限规则（显式动作清单，无 `*` 通配）。
- 回退 `scripts/db/b3_ticket_rollback.sql`（补偿迁移，须独立迁移账号在获准后执行）：仅删除本迁移 `svc_*` 规则、按外键依赖逆序删除 19 张 `svc_*` 表、删除本迁移 `svc-standard` 标准日历（无例外日时）及 `_sqlx_migrations` 20261225001400 记录；不删除、不改写任何 B1/B2/B3 既有规则与表数据（`sys_audit`/`wf_instance` 等保留）。
- 回退顺序：`b3_ticket_rollback.sql`（0014）→ `b3_project_rollback.sql`（0012/0013）→ `b3_contract_rollback.sql`（0011/0012）→ B2（0010→…→0004）→ B1（0003/0002）。已在 `it_05_06_migration_rollback_preserves_b1_b2_b3` 演练并断言：回退后 19 张 `svc_*` 表与 148 条 `svc_*` 规则移除、非 `svc_*` 规则数量与 `ct_*`/`pm_*` 规则及表保持原样、重新迁移恢复 19 表与同等规则、标准日历恢复；生产回退须逐次另批并先确认无已验收业务数据或已备份。

### 17.3 79 个接口与状态机落地

- 接口分组（79 项，API-05-001～API-05-079）：业务操作 18 项（001 客户提交工单、002 客服代录、003 客户列表、004 客户详情、005 客户补充留言、006 核实工单权益、007 分派、008 处理记录、009 调整优先级、010 登记服务工时、011 客户授权远程、012 客户确认额外收费、013 提交解决方案、014 客户反馈方案、015 客户重开、016 客户评价、017 拟定商务确认、079 登记评价回访）；建档配置 4 项（018 服务组、019 分类、020 排班、021 内部故障事件）；资料维护 1 项（022 服务组 PATCH）；人工流转 18 项（023/024 服务组启停、025/026 分类启停、027–029 故障事件、030–034 工单动作、035–037 分派接收/退回/终止、038–040 收费确认流转）；记录列表 19 项（041–059）与记录详情 19 项（060–078）覆盖 19 类 `svc_*` 资源（服务组、排班、分类、故障事件、工单、权益判定、关联、分派、沟通、附件、状态轨迹、SLA 规则、时钟、暂停、工时、远程授权、商务确认、解决记录、评价）。
- **SM0505-1 工单主档**：`new/queued/working/input/verify/closed/cancelled`，动作码 A01–A15 全部在 `state.rs` 定义；对外动作接口实现 API-05-030 A01 受理（须最新核权 `covered`、匹配服务组、按合同日历重基双钟）、031 A02 接单（仅当前主办且已接受有效分派）、032 A03 索取信息（仅主办、合同/规则允许暂停时暂停解决钟、首响继续）、033 A10 重派（主管、接任人在职、终止原分派并生成新分派、继承已耗时）、034 A11–A15 取消（按当前状态自动匹配实际动作码并返回 `action_code`，费用工时清楚、停止时钟、终止分派、释放权益占用）；A04–A09 由业务接口驱动（客户补充 API-05-005 `input→working`、方案 API-05-013 `working→verify`、客户反馈 API-05-014 `verify→closed/working`、重开 API-05-015 `closed→working`）；默认员工角色直接请求动作接口传 A04–A09 由 IAM 第一层 `403 no_matching_rule` 拒绝（不新增这些动作码 allow 规则），如经临时账户级 allow 规则穿过 IAM 则由处理器白名单统一 `422 05_030_STATE` 拒绝，双层防线避免绕过按钮外校验（决策 D-017、§17.11）。所有动作响应 `{id,status,row_version,action_code,history_id}`，`history_id` 取同事务审计事件 `sys_audit.id`；非法状态 422 `05_030～05_040_STATE`、守卫 409 `*_GUARD`、凭据/复核 422 `*_EVIDENCE`，与接口文档逐项对齐（如 05_002 身份未核验 409、05_006 权益核权/余额不足 409、05_079 已回访 409、回访时间 422）。
- 其他状态机：SM0501-1 服务组启停、SM0503-1 分类启停、SM0504-1 内部故障事件（open/fixed/closed）、SM0506-1 权益判定（pending/disputed/covered/excluded，正常由服务端计算并禁止非法跳转）、SM0508-1 分派（pending/accepted/declined/ended）、SM0513-1 时钟（running/paused/verifying/stopped）、SM0517-1 商务确认（draft/pending/offered/accepted/cleared/declined，A01 有已通过审批单直接 offered，否则 pending 待审批；A04 核清、A05/A06 拒绝/撤回需依据）。
- 列表/详情（041–078）：服务端按接口白名单筛选（非法 `422 05_0xx_FILTER`）、keyset 游标 `c:{micros}:{uuid}`（`limit` 1..=100，默认 20；非法游标 `400 05_0xx_CURSOR`）、`page.has_more/next_cursor`；金额/工时/次数按十进制字符串或整数输出；详情逐对象鉴权，不存在或不可见统一 `404 05_0xx_HIDDEN`；沿用 B2/B3 字段策略（`field_modes` full/masked/hidden）与默认敏感字段掩码，审计落脱敏后视图。

### 17.4 SLA 计时与自动关闭 Worker（A 口径）

- **默认标准日历**：`svc-standard` rev1，`Asia/Shanghai` 周一至周五 09:00–18:00；支持 `sys_calendar_day` 例外日（`is_workday`、`reason`）；分优先级默认时限（首响/解决）：P1 15/240、P2 30/480、P3 120/1080、P4 240/2700 分钟；工单提交按紧急度预置 P1～P4，受理时可核定；`warn_at` 按 `warn_rate=0.8` 在服务时间内折算，未到 80% 不预警。
- **合同服务日历优先**：`sla::resolve_sla` 优先读取关联合同最新 `active` 版本 `ct_version.service_terms` 的扩展键（A 口径，未新增合同表列）：`calendar`（内联 `timezone/week_plan/exceptions`）或 `calendar_id`/`calendar_code`（指向 `sys_calendar` 有效版本）、`sla`（按优先级 `P1..P4` 或全局 `reply_minutes/resolve_minutes/allow_pause/warn_rate`）、`allow_pause`（允许 A03 暂停解决钟）、`auto_close`/`auto_close_days`（默认 3 个工作日）、`manual_confirm`（须人工确认不自动关闭）；缺失/无效键回退标准日历与标准规则。受理 A01 时按合同日历重基双钟并保留已耗服务秒；非法合同日历不阻断开单但回退标准并留审计依据。
- **暂停/恢复**：A03 索取信息仅在规则或合同 `allow_pause=true` 时暂停解决钟（首响继续）并写 `svc_pause`；客户补充（API-05-005）恢复 `input→working` 并恢复解决钟；取消/完成停止全部时钟并闭合暂停区段。
- **告警与升级**：提交即 P1/投诉分类生成升级待办（值班/主管）；Worker `sla_alerts` 对首次超时写 `svc_clock.breach_at` 并向主办/组主管生成 `svc_reply_breach`/`svc_resolve_breach` 升级待办（唯一键幂等、重复运行不重复升级、写 `svc_clock.breach` 审计）；对接近超时（`warn_at<=now<due_at`、未 breach）生成 80% 预警待办（`svc_reply_warn`/`svc_resolve_warn`，幂等）。
- **自动关闭 Worker**：`run_ticket_worker` 在本批独立 Worker 主循环调用，逻辑可重入、失败可重试：① 到期关闭 `auto_close_due`：按 `svc_solution.close_due <= now`、`response IS NULL`、`close_type IS NULL`、`closed_at IS NULL`、工单 `status='verify'` 分批领取（`FOR UPDATE SKIP LOCKED`），同事务写解决方案 `close_type='automatic'`、`closed_at`、`close_reason`、工单 `closed`、状态轨迹与脱敏审计；例外不自动关闭：P1、投诉分类、最新权益判定 `disputed`、未清收费（pending/offered/accepted）、合同 `manual_confirm=true` 或 `auto_close=false`；重复执行与并发领取不重复关闭。② 提前 1 个工作日提醒：对未反馈且接近关闭期限的解决方案，按生效日历倒推 1 个工作日生成 `svc_solution` 的 `svc_auto_close_remind` 待办（唯一键幂等、`round_no` 区分轮次）。③ 清理关闭条件以服务日历计算 3 个工作日（`auto_close_deadline`），非自然日。

### 17.5 工单权益与扣次（CT-08/CT-09/CT-10/CT-02/CT-13，A 口径）

- **A 口径权益模型（B3-D-31）**：模块 07.17/07.18 的 `svc_right`/`svc_right_entry` 属 B4 且当前未建表；本批以客户生效合同 `ct_version(state='active')` 的标的 `ct_line.id` 作为 `svc_scope.right_id`，额度取合同 `service_terms.work_scope`/`work_scope.quota`（或服务标的 `ct_line.qty`），已用量按已核权且未取消的 `svc_scope.basis.deducted=true` 累计（取消单释放占用不计入已用；重开继承已耗时长且不新增 `svc_scope`/不重复扣次）。
- **核权（API-05-006）**：校验合同归属客户、法律状态（`active`/`terminated`）与提交时点是否处于合同生效窗口（`effective_at <= submitted_at`，`ended_at` 为空或 `submitted_at < ended_at`；窗口外 `result='excluded'`、`deducted=false`、仍落 `svc_scope` 与审计）；校验标的服务期限；余额不足拒绝 `409 05_006_RIGHT_SCOPE`（不扣次、留 `svc_scope`/审计可追溯）；通过时同事务扣减并写 `svc_scope.basis` 流水（`quota/used_before/available_before/available_after/deducted/period_ok/submitted_at/note`，`note` 记录 right_id=ct_line.id），同事务写脱敏审计；重复核权按最新 revision 幂等返回剩余额度。
- **CT-08/CT-09**：权益判定结果触发受理前置与关闭扣次校验；取消释放占用；重开不重复扣次；余额不足/争议收费/期限外均拒绝且可审计；收费确认（API-05-017/API-05-038–040）区分覆盖范围外/争议收费，争议不可直接收费（422），未清收费阻断取消与自动关闭。CT-10 告警与合同日历联动（见 §17.4；合同日历/时限优先于标准）。
- **CT-02 咨询转工单与 CT-13 脱敏**：员工代录/智能客服转入（channel 含 `ai/chat/consult/agent/智能客服/转人工/在线咨询` 等）时校验 `source_ref` 对应的 `cms_chat` 关联 `iam_member` 启用且同客户，或 `crm_inquiry` 同客户且结果 `created/appended`（客户明确确认）；匿名咨询无 `member_id` 直接拒绝 `409 05_002_IDENTITY_UNVERIFIED`；仅保存必要摘要并经 `sanitize_summary`/`redact_text` 脱敏后用于审计与关联摘要，不写知识稿件（CT-13 知识沉淀/审核归模块 11/B5，本批只保证脱敏字段与原文可追溯，不宣称知识链路通过）。

### 17.6 客户门户三页（UI-05-01～03，披露 scope 与隔离）

- 门户接口：`POST /api/v1/portal/tickets`（001 提交）、`GET /api/v1/portal/tickets`（003 列表）、`GET /api/v1/portal/tickets/{id}`（004 进度详情），以及子动作 005 补充留言、011 远程授权、012 确认额外收费、014 反馈方案、015 重开、016 评价。全部要求客户端身份域（`realm=customer`）、`iam_member` 启用、会话站点准入（`iam_member_site`/`site_id` 与授权站点集合）与工单归属当前客户企业；子动作按 `portal_*` 权限点逐对象鉴权。
- **可见范围**：列表/详情仅可见当前客户企业内满足任一通道的工单：本人提交；`iam_member.member_role='admin'`；或 `ct_disclosure`（未撤销、关联已核权合同版本）`scope` 含 `tickets/ticket/service/all`；无任何通道返回 `422 05_003_TICKET_SCOPE`（列表）/`422 05_004_TICKET_HIDDEN`（详情越权/非本企业/站点不匹配）。列表游标 `c:{micros}:{uuid}` 按 `(updated_at,id)` 倒序并逐行过滤不可见项；仅返回对客字段（id、ticket_no、title、submitted_at、status），不返回主办、工时分、成本、内部备注。
- **详情裁剪**：仅返回 `svc_message.visibility='public'` 消息（内部备注不返回、不泄露存在性）；附件仅返回 `visible=true` 的 `file_id`；`verify/closed` 状态返回最新轮次方案摘要与 `row_version` 供 If-Match；门户写操作同走 `Idempotency-Key` 首响应快照、`If-Match` 428/412、同事务脱敏审计与状态机校验。
- **提交回访与评价 scope**：客户提交评价（API-05-016）须为本人/可见工单且仅已关闭轮次一次（重复/未关闭 `409 05_016_RATED`），低分（≤2）自动生成主管回访待办；员工登记回访（API-05-079）须主管且限获派工单、`callback_at` 不早于评价且不晚于当前（`422 05_079_CALLBACK_TIME`）、仅一次（`409 05_079_CALLBACK_DONE`）、同幂等键重放返回首响应快照不重复写入。客户反馈（API-05-014）校验方案属于当前工单且为最新轮次（非当前方案 409）；客户重开（API-05-015）校验关闭后 7 个自然日内（超期 `422 05_015_NEW_TICKET_REQUIRED`），继承已耗时长且不重复扣次。

### 17.7 最小权限规则（148 条，显式动作清单，无 `*` 通配）

| 角色 | 工单权限（要点） | 范围 |
|---|---|---|
| `project_service`（0006，70 条） | 服务组/排班/分类/故障事件/工单/权益/关联/分派/沟通/附件/轨迹/SLA/时钟/暂停/工时/远程/收费/方案/评价 19 类 list/read 与档案/业务写；受理/接单/索取/重派/取消、启停、故障处理、分派接收退回终止、收费拟定/核清/拒绝、回访等显式动作；配置对象共享可见 | all_authorized（业务对象再按规则范围与对象级校验） |
| `sales_manager`（0004，25 条） | 服务组/排班/分类/故障事件/工单/分派/收费/评价 list/read，受理、重派、取消、优先级、核权、派单终止、收费拒绝、回访等主管动作（不含档案创建/收费拟定等客服日常） | all_authorized |
| `finance`（0007，6 条） | 工单/收费 list/read、收费核清 A04/A05（不含收费拟定/客户确认） | all_authorized |
| `auditor`（0008，38 条） | 19 类 `svc_*` 记录 list/read 只读审计 | all_authorized |
| `customer_member`（0009，9 条） | 门户 `svc_ticket` portal_create/portal_list/portal_read/portal_message/portal_reopen、`svc_solution` portal_feedback、`svc_rating` create、`svc_remote` portal_create、`svc_charge` portal_confirm（服务端按身份域、成员、站点与披露 scope 复核） | all_authorized |
| `org_admin` / `sales` / `site_operator` / `product_admin` | 无 `svc_*` 规则（默认无权限，最小权限） | — |

- 新迁移仅新增 `resource LIKE 'svc_%'` 规则，不修改 B1/B2/B3 既有规则；回退仅删除 `svc_*` 规则，不误删既有规则（`it_05_06` 断言非 `svc_*`、`ct_*`、`pm_*` 规则数量前后一致）。

### 17.8 测试与验证（真实 PostgreSQL 18 隔离库）

- 新增集成测试 `apps/api/tests/b3_ticket_integration.rs`（6 项，固定时钟，每用例独立隔离库）：
  - `it_05_01_ticket_flow_state_idempotency_ifmatch`：员工代录→核权→分派→接单→处理记录（内部备注不外泄）→客户补充→工时→暂停→方案→客户反馈关闭；幂等首响应快照、缺 If-Match 428/旧版 412、非法动作 422 状态码、按钮外动作拒绝、客户重开继承时长且不重复扣次、取消释放权益占用、导出受限（管理员导出 `svc-ticket` 422 `INVALID_FIELD`）。
  - `it_05_02_sla_calendar_holiday_contract_priority`：周五 17:50 P1 首响/解决时限跨周末与节假日顺延；P1 提交即通知值班/主管；标准日历节假日例外顺延；合同服务日历/时限优先并在受理时按合同日历重基（含周一合同节假日 → 周二 09:05 CST）；80% 预警幂等与超时 `breach_at`/升级待办幂等。
  - `it_05_03_auto_close_worker_idempotent_and_exceptions`：3 工作日到期自动关闭、提前 1 工作日提醒、重复执行幂等；P1、投诉分类、争议权益、未清收费等例外不关闭。
  - `it_05_04_rights_deduct_exhaust_dispute_consult_redaction`：按有效合同标的扣次与余额展示；余额不足 `409 05_006_RIGHT_SCOPE` 且审计/流水拒绝留痕；争议收费 422；期限外 `excluded` 不扣次；CT-02 匿名咨询拒绝 409、已确认会话转工单成功；CT-13 摘要脱敏入库。
  - `it_05_05_portal_scope_visibility_feedback_rating_callback`：门户未披露/跨客户/非成员/无站点准入拒绝（05_003/05_004）；管理员与披露 scope 可见；详情不泄露内部备注与内部附件；反馈非当前方案 409；评价仅关闭轮次一次（重复 409 05_016_RATED）；回访绑定主管/时间/一次性与同幂等键重放；超期重开 422 05_015_NEW_TICKET_REQUIRED；导出受限 422 `INVALID_FIELD`。
  - `it_05_06_migration_rollback_preserves_b1_b2_b3`：19 表/148 条 `svc_*` 规则/标准日历存在且无 `*` 通配；回退仅删本批内容并保留 B1/B2/B3 规则与表（`ct_*`/`pm_*` 等规则数量与表保持原样）；重新迁移恢复 19 表、148 条规则与标准日历；`it_15_04_migration_separation_audit_rollback` 已同步加入 S3 回退步骤并验证全链回退/重迁移。
  - `it_05_07_action_whitelist_iam_403_and_handler_422`：A04–A09 默认角色 IAM 403 + 只读角色越权 403；临时账户级 allow 穿过 IAM 后处理器 422 `05_030_STATE`；428/412、状态与轨迹零变更、清理临时规则后恢复 403（§17.11 S3-FIX-03）。
  - `it_05_08_auto_close_reopen_contract_boundary_and_portal_scope`：自动关闭 Worker 到期前后 1 秒 SLA 边界与幂等；门户未披露/跨企业 `05_004` 与重开 `05_015`；缺/旧 If-Match 428/412；自动关闭 `response IS NULL` 重开 `422 05_015` 且不写状态/时钟；客户确认关闭 7 自然日边界（超 1 秒 422、恰好 7 日 200）与同键幂等重放不重复轨迹/时钟/扣次（§17.11 S3-FIX-01）。
  - `it_05_09_scope_reverify_revision_and_negative_paths`：核权 428/412、非主管越权 403 不扣次、同键重放、新键二次核权 200 幂等返回原 `scope_id`/`available` 不重复扣次、`disputed` 补齐资产后 `revision=2` 扣次、再次命中最新 `covered` 不新增行（§17.11 S3-FIX-02）。
- 单元测试（`hope-ticket` 6 项）：`ticket_no_uses_beijing_date`、`credential_detection`、`money_parse_limits_scale`、`business_minutes_cross_weekend_and_night`、`business_seconds_between_skips_off_hours`、`holiday_exception_excludes_day`；`hope-core` 权限目录唯一性测试自动覆盖 79 个 `API-05-xxx`。
- 本地门禁：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --workspace --all-features`（真实 PostgreSQL 18 隔离库）全绿；`python3 scripts/ci/check_docs.py` 与需求归档 `sha256sum -c` 通过。测试口径与 CI 结果见 `docs/PROGRESS.md` S3 行与交付汇报。

### 17.9 契约差异与未决口径登记（B3-D-31～）

| 编号 | 事项 | 依据/冲突 | 保守处理 | 影响/后续 |
|---|---|---|---|---|
| B3-D-31 | 跨批权益表 `svc_right`/`svc_right_entry`（07.17/07.18）未建 | 数据库详细设计 07.17/07.18 与 CT-08/CT-09 以权益次数表扣减；`svc_right` 及 `svc_right_entry` 属产品与软件资产 B4 | A 口径：以生效合同 `ct_version(state='active')` 的 `ct_line.id` 作 `svc_scope.right_id`，额度取合同 `service_terms.work_scope`/`quota`（缺省 `ct_line.qty`），已用按 `svc_scope.basis.deducted=true` 且未取消单累计；扣次流水写 `svc_scope.basis`（quota/used_before/available_before/available_after/deducted/period_ok/submitted_at）+ `sys_audit`；取消释放占用，重开不重复扣次，余额不足 `409 05_006_RIGHT_SCOPE` 并留拒绝流水/审计 | B4 建 `svc_right`/`svc_right_entry` 后接入真实权益余额与生效/续费联动；当前不建跨批表、不伪造资产权益状态，CT-08/CT-09 权益跨模块正向链路标为 B4 待联验 |
| B3-D-32 | 合同服务条款扩展键 | 正式数据库/合同 `ct_version.service_terms` 未定义服务日历/SLA 专用键；A 口径要求合同日历优先 | 在 `ct_version.service_terms` 读取扩展键：`calendar`（内联 timezone/week_plan/exceptions）或 `calendar_id`/`calendar_code`、`sla`（按优先级或全局 reply_minutes/resolve_minutes/allow_pause/warn_rate）、`allow_pause`、`auto_close`、`auto_close_days`（默认 3 个工作日）、`manual_confirm`；未配置/无效回退 `svc-standard` 与标准 SLA；不新增合同表列、不改写合同模块结构 | 后续合同模板/UI 可正式登记服务条款字段；当前合同只读解析，不反向写合同表 |
| B3-D-33 | 工时核准/暂停恢复无独立接口 | API-05-001～079 仅含 010 登记工时，无工时确认/计费与独立暂停/恢复端点；矩阵含工时与暂停状态 | 工时落 `svc_worklog`，取消校验存在未确认工时（`confirmed_minutes IS NULL`）返回 409 守卫；暂停经 A03 索取信息并受规则/合同 `allow_pause` 限制，恢复由客户补充（005）或方案处理驱动，不伪造审批/计费接口 | 工时审核/计费、临时恢复专用动作与审批中心（B5）/B4 财务按量结算衔接 |
| B3-D-34 | 门户资产表缺席 | 07.18 资产实例等表属 B4；API-05-001/006 含 `asset_id/env_id/release_id` 字段 | 这些字段保留 UUID 列与索引，不建跨批外键；001/006 等接口仅接收/回显必要标识，不做资产归属校验（无表可验），不因此放宽合同/客户/站点与披露 scope 校验 | B4 建表后补资产/环境/版本归属校验与物理外键；当前字段视为提示性关联 |
| B3-D-35 | 导出受限 | 02 正式需求 §3 与 A 口径要求导出不扩大权限；B2 通用导出白名单仅含 CRM 四类 | 不新增工单导出接口，不将 `svc_*` 加入 B2 通用导出白名单（请求 `object_type='svc-ticket'` 返回 `422 INVALID_FIELD`）；工单读取仅通过带逐对象鉴权/字段策略/审计的列表与详情接口，门户不返回内部字段 | 后续如需受控批量导出，须单列接口、字段白名单、审计与下载再鉴权并按重大范围另批 |
| B3-D-36 | 动作码入口与内部流转 | API 接口文档模块 05 仅列 A01/A02/A03/A10/A11 五个工单动作端点；状态机 A04–A09 由业务动作驱动 | 保持 IAM 仅种子 A01/A02/A03/A10/A11，不新增 A04–A09 allow 规则（不放宽鉴权）；默认员工角色直连 A04–A09 由 IAM 第一层 `403 no_matching_rule` 拒绝并记拒绝审计，若经临时账户级 allow 规则穿过 IAM 则由处理器白名单统一 `422 05_030_STATE` 拒绝（A11 按当前状态映射实际 A11–A15）；A04–A09 仅由补留言/方案/反馈/重开等业务接口在状态机内驱动（决策 D-017、§17.11） | 前端/05 按双层拒绝验证“按钮外动作”不能绕过状态机与对象鉴权 |
| B3-D-37 | 跨批标的外键不建 | 数据库详细设计跨模块关联；`svc_scope.release_id/asset_id/env_id/right_id`、`svc_remote.env_id`、`svc_solution.release_id`、`svc_transition.history_id` 指向 B4/B6 或历史表 | 保留 UUID 列与索引，不建物理外键；`svc_transition.history_id` 暂存同事务审计 id（与 B3 合同/项目一致） | 跨批表落地后按批次追加外键；不阻断本批状态机、审计与回退 |
| B3-D-38 | 门户披露与成员准入 | API-05-001～005/011/012/014/015/016 要求客户门户；B3 合同未提供 `ct_disclosure` 维护接口（TBD-49） | 门户统一校验客户身份域、`iam_member` 启用、站点准入、`ct_disclosure` 未撤销且 `scope` 含 `tickets/ticket/service/all`（或本人提交、`member_role='admin'`）；无任何通道列表 `422 05_003_TICKET_SCOPE`、详情越权 `422 05_004_TICKET_HIDDEN`；仅返回对客消息与可见附件，不暴露内部备注/内部附件/内部轨迹；`ct_disclosure` 数据由既有合同/运维夹具维护 | `ct_disclosure` 授予/收回接口待合同模块后续批次补齐；当前不新增披露写接口、不放宽校验 |
| B3-D-39 | CT-13 知识沉淀链路边界的脱敏 | CT-13 要求工单转知识脱敏、内部审核与对外独立审核；知识库与审核属模块 11/B5 | 本批在工单侧仅做摘要脱敏（`redact_text`/`sanitize_summary`）与审计脱敏，不生成知识稿件、不写模块 11 表、不宣称知识审核通过；原文留存于工单业务表并受逐对象鉴权与披露 scope 控制 | 模块 11/B5 接入工单脱敏摘要与审核流后完成 CT-13 正向验收 |
| B3-D-40 | 通知与待办边界 | 工单 P1/投诉升级、分派待接收、退回重派、低分回访、自动关闭提醒与 SLA 预警/超时需通知 | 统一写 `desk_todo`（按 `(object_type, object_id, node_key, round_no, account_id)` 唯一键幂等）与同事务审计；不接短信/邮件/外部投递（B6 适配器），不因通知失败回滚业务事实 | B6 消息中心与投递适配器读取/推送；部署前替换带外投递适配器 |

### 17.10 已知边界与后续批次

- B3 S3 仅模块 05 工单管理后端与契约（19 张 `svc_*` 表、79 个接口、12 页服务端能力；客户门户 3 页 + 员工端 9 页）；前端（`apps/admin-web`、`apps/web`）未改动，由 04 按本契约对接；不合并 main、不打 tag、不部署。
- B4：`svc_right`/`svc_right_entry` 真实权益、`fin_*` 应收/核销、资产与环境表、按量结算与工时计费；B5：审批中心创建/决定接口（收费/减免审批消费侧已按 `wf_instance` 预留）、知识库 CT-13 正向链路；B6：工作台/消息统一投递与报表。
- 本批未宣称 §19 全量通过：已覆盖工单侧场景（SLA 计时与节假日、自动关闭 Worker、权益扣次与余额不足、回访幂等、门户披露与越权、428/412、回退演练）；§19 其余财务、资产、跨模块端到端验收留 B4/B6 与 05 独立验收。

### 17.11 S3 前端联调只读缺陷与口径修复（分支 `b3/ticket-fix`，自 `origin/b3/ticket` `1a3322a` 新建，2026-12-25）

> 依据：04 在 `b3/ticket-frontend`（`ac7665c`）的真实联调证据 `/home/trae/b3-ticket-frontend-evidence/e2e-results.json`、其 `PROGRESS` S3 前端行「遗留上报（后端只读未改）」及本文件 §17.9 `B3-D-36`；按负责人批准的 A 方案「先修后端再复跑」，不改前端页面代码；不合并 main、不打 tag、不部署。

| 编号 | 现象（04 联调复现） | 根因 | 修复位置与口径 |
|---|---|---|---|
| S3-FIX-01（对应 04 遗留②） | 非客户确认自动关闭工单（`svc_solution.response IS NULL`）通过门户 `POST /api/v1/portal/tickets/{id}/reopen` 重开返回 500 `INTERNAL`（契约应 `422 05_015_NEW_TICKET_REQUIRED`，`portal-new-instead` 不展示），前端如实报错未伪造成功 | `crates/ticket/src/ops.rs::portal_reopen` 将可空列 `response` 解码为非空 `String`，`NULL` 触发 SQLx 解码错误并被映射为 500 | `response` 改为 `Option<String>`（`type SolutionRow`），仅 `response = Some("confirmed")` 的原结案轮次允许重开；自动关闭/未确认轮次统一返回 `422 05_015_NEW_TICKET_REQUIRED` 且不写时钟/轨迹/状态/版本（契约优先，对齐 API-05-015 错误码） |
| S3-FIX-02（对应 04 遗留③） | 对已有 `svc_scope` 行的工单使用新 `Idempotency-Key` 再次调用 `POST /api/v1/staff/tickets/{id}/scopes` 返回 500 `INTERNAL`；同键重放正常、额度不重复扣 | `crates/ticket/src/service.rs::verify_scope` 将 `integer` 列 `svc_scope.revision` 解码为 `Uuid`，凡存在历史核权行即触发类型解码失败 | `revision` 解码类型改为 `i32`；最新 `covered` 命中时幂等返回原 `scope_id`/`available` 不新增行不重复扣次；最新为非 `covered`（如 `disputed`/`excluded`）时按 `MAX(revision)+1` 追加新版本并扣次（对齐 API-05-006 与幂等/扣次口径） |
| S3-FIX-03（对应 04 遗留①，`B3-D-36` 口径） | 默认员工角色（`project_service` 等）直连 `POST /api/v1/staff/actions/svc-ticket/{id}/sm0505-1-a04`～`a09` 实测先命中 IAM 403 `no_matching_rule`（`iam_rule` 仅种子 A01/A02/A03/A10/A11 且记 deny 审计），而 §17.9 原写「直接 `422 05_030_STATE`」；临时插入账户级 allow 规则穿过后处理器实测 `422` | 口径歧义：正式 API 接口文档仅定义 A01/A02/A03/A10/A11 五个动作端点，A04–A09 非正式端点；IAM 规则面与处理器白名单两层既有行为未在文档区分 | 决策 `docs/PROJECT.md` D-017：选保守方向，**保持 IAM 仅种子 A01/A02/A03/A10/A11，不新增 A04–A09 allow 规则、不放宽鉴权**；默认直连返回 IAM 403 `no_matching_rule`（拒绝审计落库、状态/版本不变）；若经临时账户级 allow 穿过 IAM，处理器白名单仍 `422 05_030_STATE` 拒绝（双层防线）；更新 §17.3/§17.9 与追踪矩阵文案，不改前端、不改鉴权/租户隔离 |

- 迁移：本次为服务端类型解码与文档口径修复，**无需新增迁移**（未建 0015）；现有 0014 迁移、回退脚本与 B1/B2/B3 既有规则保持不变。
- 本地门禁：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --workspace --all-features`（真实 PostgreSQL 18 隔离库；Rust **92** 项 = 单元 42 + 集成 50：b1 8 / b2 19 / b3 6 / b3_project 8 / b3_ticket 9）、`python3 scripts/ci/check_docs.py`、`(cd docs/requirements && sha256sum -c SHA256SUMS.txt)`；迁移重复执行幂等、`hope-migrate check-separation`（`violations=0`）与 `it_05_06`/`it_15_04` 回退演练通过。实现提交 `b20316f`，CI run `51786188508` 四任务 success（文档与基线、探测业务目录、Rust、Node）。分支 `b3/ticket-fix`，`docs/PROGRESS.md` S3 后端行保持「待验收」待 05 独立验收。

### 17.12 S3 SLA 三项验收阻断整改（分支 `b3/ticket-sla-fix`，自 `origin/b3/ticket-frontend` `7010a97`（含 `df0a1c4`）新建，2026-12-25）

> 依据：05 独立验收 [docs/QUALITY.md](QUALITY.md) §19 阻断 `B3-S3-QA-01`～`03` 与 02 正式需求 §3.4.3/§3.4.4、§3.5、数据库详细设计 05.13/05.14；不改前端页面、不合并 main、不打 tag、不部署。

| 编号 | 根因（QUALITY §19） | 统一修复位置与口径 |
|---|---|---|
| `B3-S3-QA-01` | `resume_resolve_clock` 将暂停区段 `service_seconds_between(started_at, now)` 累加进 `spent`；`svc_pause.excluded_seconds` 已算未扣；ops/worker/defs 同类累加 | `crates/ticket/src/sla.rs` 新增统一时间账户 `is_accruing` / `settled_spent_seconds` / `excluded_seconds` / `reanchor_clock`：仅 `running` 累计服务秒，`paused` / `verifying` / `stopped` 一律停表冻结；恢复时 `spent_seconds` 不增加、暂停区段秒数单列 `svc_pause.excluded_seconds`，`due_at/warn_at` 由恢复时刻按剩余时限顺延。`service.rs::resume_resolve_clock`、`ops.rs`（提交方案/客户退回/停止时钟）、`defs.rs`（受理重基/A03/A10/取消停钟）、`worker.rs`（自动关闭停钟）全部改用统一口径；旧日历结算已耗、新规则/新日历重算到期在受理重基与改优先级处显式区分 |
| `B3-S3-QA-02` | Worker 超时查询包含 `paused`（及 `verifying`），暂停中 `due_at` 已过即写 `breach_at` 并生成升级待办 | `crates/ticket/src/worker.rs::sla_alerts` 首次超时查询改为 `status = 'running'`（80% 预警原已仅 `running`）；A03 暂停时 `reanchor_clock` 冻结到期，恢复后再按剩余时限起算；`paused` 且 `due_at` 已过不写 `breach_at`、不生成 `svc_resolve_breach` 待办 |
| `B3-S3-QA-03` | 提交方案进入 `verifying` 未冻结/顺延 `due_at`；客户退回把等待时段 `service_seconds_between(started_at, now)` 计入已耗并缩短 `due_at`；Worker 对 `verifying` 判超时 | 提交方案（`ops.rs`）按统一账户结算 running 段后置 `verifying`，`due_at/warn_at` 冻结，并以 `svc_pause(kind='verify', basis=提交方案第 N 轮待客户确认)` 单列等待客户时段（与既有 `kind='input'` 共用同一时钟账户与闭合逻辑）；客户退回 `verifying→running` 不累计等待时段，关闭 `svc_pause` 记录 `excluded_seconds`，按剩余时限从退回时刻续算；确认关闭/自动关闭/取消均闭合 `svc_pause` 并按状态口径结算；`verifying` 不参与 Worker 超时升级 |

- 迁移：**无需新增迁移（未建 0015）**；`svc_clock` 现有 `status/spent_seconds/warn_at/due_at/started_at/breach_at` 与 `svc_pause.kind/starts_at/ends_at/excluded_seconds` 已满足，0014 迁移与回退脚本、B1/B2/B3 既有规则不变。
- 新增测试：`crates/ticket/src/sla.rs` 单测 3 项（暂停排除/等待客户冻结退回/停止与零耗时探针）覆盖统一账户；`apps/api/tests/b3_ticket_integration.rs` 新增 `it_05_10_sla_time_account_pause_verifying_and_worker`（暂停跨 2 服务小时恢复 `spent_seconds=0` 且 `due_at` 顺延无错位、保留暂停前段耗时、`verifying` 等待约 2 服务小时后退回 `spent/due_at` 不偏移、`paused`/`verifying` 且 `due_at` 已过 Worker 不写 `breach_at` 不生成升级待办）与 `it_05_11_sla_regression_thresholds_warn_calendar_auto_close_boundary`（P1–P4 阈值与 80% 预警、80% 待办幂等且未误升级、合同日历/时限优先重基、3 工作日自动关闭期限、到期前 1 秒不触发/到期即触发、自动关闭幂等）。
- 本地门禁：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --offline --workspace --jobs 3`（真实 PostgreSQL 18 隔离库；Rust **97** 项 = 单元 45 + 集成 52：b1 8 / b2 19 / b3 6 / b3_project 8 / b3_ticket 11）、`python3 scripts/ci/check_docs.py`、`(cd docs/requirements && sha256sum -c SHA256SUMS.txt)`；迁移 15 文件两次幂等、`hope-migrate check-separation`（`violations=0`）与 `it_05_06` 回退/重迁移通过。实现提交 `0a9f890`，CI run `51796935951` 四任务 success（文档与基线、探测业务目录、Rust、Node）。分支 `b3/ticket-sla-fix`；`docs/PROGRESS.md` S3 后端行保持「待验收」，待 05 按 §19 探针复验后评估转段。

## 18 B4 财务批次 S1：应收与收款核销（后端与契约，分支 `b4/backend`）

> 依据：`docs/PRODUCT.md` §11（B4 范围、B4M6-01～60、TBD-77～92、B4-P0-1～4）、正式需求 02 §4、数据库详细设计 06.01～06.25、API 接口详细设计 API-06、专项操作权限与状态机矩阵、`AGENTS.md`。分支 `b4/backend` 自 `b4/scope`（`efe0005`）新建；不合并 main、不打 tag、不部署。S1 范围仅 UI-06-01～06；S2 退款与开票、S3 对账与账单中心未实施、不伪造接口。

### 18.1 工程结构与挂载

- 新增 crate `crates/finance`（`hope-finance`）：`lib.rs`（金额/时间/文件校验工具）、`models.rs`（请求体）、`state.rs`（SM0601-1、SM0602-1、SM0605-1、SM0609-1、SM0610-1、SM0611-1、SM0612-1、SM0613-1 与派生）、`service.rs`（计划/用量/期间/账户/调整/催收）、`ops.rs`（流水预检与导入、到账、认领审批、核销分配、反核销）、`query.rs`（15 个 S1 资源列表/详情与 SQL 数据范围、账户号掩码）、`worker.rs`（`FIN_AUTO_BOOK` 定时与事件消费）、`files.rs`（TBD-90 A 下载守卫）。
- `apps/api/src/handlers/finance.rs`：S1 业务写接口与流转动作；`routes.rs` 挂载 `/api/v1/staff/receivable-plans`、`/usages`、`/receivable-lines/{id}/adjustments`、`/receivables/{id}/contacts`、`/receipt-imports`、`/receipts`、`/receipts/{id}/claims`、`/claims/{id}/allocations`、`/allocations/{id}/reversals`、`/definitions/fin-period`、`/actions/fin-period/{id}/{action}`、`/actions/fin-plan/{id}/{action}`、`/actions/fin-bank-account/{id}/{action}`、`/actions/fin-import/{id}/{action}`、`/actions/fin-claim/{id}/{action}`。
- 通用记录路由 `/api/v1/staff/records/{resource}[/{id}]` 在 `handlers/records.rs` 接入 `hope_finance::query::internal_of`，支持 S1 15 个资源：`fin-receivable`（040/069）、`fin-ar-line`（041/070）、`fin-plan`（042/066）、`fin-trigger`（043/067）、`fin-usage`（045/068）、`fin-adjustment`（046/071）、`fin-dunning`（047/077）、`fin-bank-account`（048/073）、`fin-import`（049/074）、`fin-receipt`（050/075）、`fin-claim`（051/076）、`fin-allocation`（052/078）、`fin-allocation-line`（053）、`fin-period`（065/072）、`fin-account-profile`（064/089）。
- IAM：`crates/iam/src/service.rs` 注册 25 个 `fin_*` 静态资源并新增 `fill_fin_target`（按表链路推导主体/客户/负责人；无对应行返回 None→404，不泄漏他方对象存在性）；`crates/core/src/authz.rs` 将 `fin_*` 纳入对象隔离检查；`crates/core/src/permissions.rs` 追加 API-06 89 个权限点与 11 个参数化尾码；`apps/worker/src/main.rs` 周期调用 `hope_finance::worker::run_finance_worker`。

### 18.2 迁移与回退（0015，只追加）

- `migrations/20261226000100_b4_finance.sql`（序号 0015）：建 06.01～06.25 共 25 张 `fin_*` 表（含主键/唯一/CHECK/索引与跨表外键；`fin_account_profile.profile_id` 无物理外键，按 TBD-79 A 顺延模块 15）；新增内置角色 `finance_lead`（`01900000-0000-7000-8000-000000000010`）；为 finance(0007)、finance_lead(0010)、sales(0003)、sales_manager(0004)、auditor(0008) 写入显式最小规则（无 `*` 通配），并为 finance/finance_lead/auditor 写入 `self` 范围的 `sys_file`/`sys_upload` 最小规则（§11.5.4）。
- `scripts/db/b4_finance_rollback.sql`：仅删除本迁移新增内容——`fin_*` 规则、0015 新增的三角色 `sys_file`/`sys_upload` 规则、`finance_lead` 角色（仅无绑定/规则时）、逆序 DROP 25 张表、删除 `_sqlx_migrations` 0015 记录；不触碰 B1/B2/B3 既有规则与表。已纳入 `apps/api/tests/b1_integration.rs::it_15_04_migration_separation_audit_rollback` 演练（先回退 B4 再回退 B1，回退后 `fin_*` 表与规则为 0，重新迁移恢复）。
- `scripts/db/b4_bank_account_init.sql`：TBD-79 A 受控建档脚本（非 HTTP），以 psql 变量写入 `fin_bank_account`、可选关联 `fin_account_profile` 并写 `sys_audit`；撞唯一约束时不建第二行，写拒绝审计并以非零码退出。

### 18.3 S1 接口与错误码要点

| 接口 | 路径/动作 | 关键口径 |
|---|---|---|
| API-06-001 | `POST /api/v1/staff/receivable-plans` | 仅 `locked/active` 版本；`installment` 必须 JSON 整数、`conditions` 非空、`trigger_type` 合法、`required_keys` 非空、`split_ratio` 合计=1；非浮动 `ct_line.amount` 合计≠计划合计 → 409 `06_001_PLAN_SUM`；同期次重复/库内冲突 → 409 `06_001_PLAN_CONFLICT` 且整批回滚 |
| API-06-002 | `POST /api/v1/staff/usages` | 仅浮动项；同 `line_id+batch_no` → 409 `06_002_USAGE_DUP`；未来时间 422；自动建/复用 `trigger_type='usage'` 计划并写 `fin_trigger`；开放期+`FIN_AUTO_BOOK` 开则入账，否则保留 `fin_usage`、计划 waiting 并生成财务待办 |
| API-06-003 | `POST /api/v1/staff/receivable-lines/{id}/adjustments` | 必带 `If-Match`（428/412）；审批绑定 `fin_adjustment/create/object_id=ar_line.id/source_version=ar_line.row_version`，复核人须具 `fin_adjustment:update` 且非申请人；期间关闭 → 422 `06_003_PERIOD_LOCKED`；调减低于已核销 → 422 `06_003_REVERSE_FIRST`；`defer` 须 `delta=0` 且 `new_due` 严格晚于原到期；`bad_debt` 仅标记不改应收 `status`；批准减免/调价使应收为 0 且未核销时内部走 SM0605-A07 置 `reversed` |
| API-06-004 | `POST /api/v1/staff/receivables/{id}/contacts` | `settled` → 409 `06_004_AR_SETTLED`；登记不推进应收状态；销售/主管按客户范围可登记 |
| API-06-005 | `POST /api/v1/staff/receipt-imports` | 文件须 `ready` 且上传人本人（否则 422）；同账户同摘要重复预检幂等返回原 `import_id`（200）；列缺/表头错 → 422 `06_005_BANK_FORMAT`；中文表头（交易日期/交易号/付款方/金额/币种/用途）；重复行/失败行写误差 CSV（`sys_file`+`sys_file_blob`）并返回 `errors_id` |
| API-06-006 | `POST /api/v1/staff/receipts` | 停用账户 → 422 `06_006_ACCOUNT`；到账北京日须落在同主体开放期间 → 422 `06_006_PERIOD_LOCKED`；同账户 `trade_no` 重复 → 409 `06_006_TRADE_DUP`（空 `trade_no` 允许多条）；币种须与账户一致 |
| API-06-007 | `POST /api/v1/staff/receipts/{id}/claims` | `If-Match` 针对到账 `row_version`；代付（付款方≠客户名称）缺 `proof_id` → 422 `06_007_PAYER_PROOF`；占用=待审+已批合计（锁到账 `FOR UPDATE`），超额 → 422 `06_007_CLAIM_EXCESS`；待审认领不改变到账状态 |
| API-06-008 | `POST /api/v1/staff/claims/{id}/allocations` | 认领须 `approved`；显式 `items` 合计=amount 且 `ar_id` 不重复；未指定按 `due_on, ar_no, id` 跨 AR 分配，每 AR 一张 `fin_allocation` 主单；**跨合同判据（D-019）**：`claim.contract_id IS NULL`（客户预收）核销到任意合同、或非空核销到不同合同应收，均须一次性消费 `fin_allocation/cross_contract` 审批（缺失/不符/复用 → 422 `06_008_APPROVAL`）；跨主体 403，客户/主体/币种混杂 → 409 `06_008_SCOPE_MIXED`；超额/已结清/无可核销应收 → 422 `06_008_AR_EXCESS`；按 AR 行余额比例 HALF_UP 分摊、尾差归可容纳最大行；更新应收（SM0605）与认领净额，结清清除开放逾期待办 |
| API-06-009 | `POST /api/v1/staff/allocations/{id}/reversals` | 仅正向原单可冲；一次性消费 `fin_allocation/reverse` 审批；累计冲回超原额 → 422 `06_009_REVERSAL_EXCESS`；写负向 `fin_allocation` 与负向 `fin_allocation_line`（`original_id` 指原行），按净额回算应收/认领，不记退款 |
| API-06-021/022 | `POST /definitions/fin-period`、`POST /actions/fin-period/{id}/{action}` | 仅 finance_lead；同主体开始日重复 → 409 `06_021_DUPLICATE`，重叠/结束早于开始 → 422 `06_021_CONSTRAINT`；关账（`sm0601-1-a01`）`reason` 必填，有未清异常须已批结转审批否则 409 `06_022_GUARD`；成功写 `closed_by/closed_at/approval_id/exceptions` 快照；已关再调/非法尾码 → 422 `06_022_STATE`（非 200） |
| API-06-023/024 | `POST /actions/fin-plan/{id}/{action}` | 统一由 `finance::transition_plan` 按尾码分派（D-019）：`sm0602-1-a01` 财务入账（waiting→booked，生成应收）；`sm0602-1-a02` 仅财务主管取消（waiting→cancelled），取消前置=计划所属版本存在更高修订且 `active/replaced` 的已生效版本，或合同 `terminated/void`，且无应收（否则 409 `06_024_GUARD`）；`booked` 调 024 → 422 `06_024_STATE`；未知尾码 IAM 403 + 处理器白名单 422 `06_023_STATE` |
| API-06-025/026 | `POST /actions/fin-bank-account/{id}/{action}` | 仅 finance_lead；`reason` 必填；`If-Match` 必需 428；停用/启用 SM0609-1 |
| API-06-027 | `POST /actions/fin-import/{id}/{action}` | pending 仅 `a01`，failed 仅 `a02`（重试只补未成功行并按实际生成到账数统计），其余 → 422 `06_027_STATE`；无开放期的行失败不建到账；终态 `done/failed`，内部动作码记审计 |
| API-06-028/029/030 | `POST /actions/fin-claim/{id}/{action}` | 028 通过须 `conclusion` 1..1000；028/029 强制复核人 `employee_id`≠申请人否则 409 `06_028_GUARD`/`06_029_GUARD`；通过/驳回后按已批合计重算到账 SM0611 状态；030 撤销须 `allocated/frozen/refunded=0` 且无生效退款否则 409 `06_030_GUARD` |
| API-06-040～053、064、065～078、089 | `GET /api/v1/staff/records/{resource}[/{id}]` | 服务端逐对象鉴权 + SQL 数据范围过滤（主体硬隔离；销售/主管按负责或协作客户范围，不混入他客户）；字段与筛选按 API 文档，未知筛选 422 `06_0xx_FILTER`、非法游标 400 `06_0xx_CURSOR`、不可见详情 404 `06_0xx_HIDDEN`；`fin-bank-account` 详情与列表 `account_ref` 默认掩码（仅 `field_modes=full` 明文） |

- 统一错误 HTTP 口径：业务规则/审批不符/状态不允许为 422（`ApiError::state_conflict`）；前置守卫、重复与唯一冲突为 409（`ApiError::guard`）；缺 `If-Match` 428、旧版本 412；无规则/范围外 403；不可见对象统一 404。所有写操作经 `start_write`/`finish_write_snapshot` 实现 `Idempotency-Key` 首响应快照重放，同事务写脱敏 `sys_audit`（不建 `sys_state_history`，TBD-78 A）。

### 18.4 状态机与派生口径

- SM0601-1 财务期间（open→closed）；SM0602-1 收款计划（waiting→booked/cancelled）；SM0605-1 应收（A01–A07，含减免/调价清零 `unpaid→reversed`）；SM0609-1 资金账户（active⇄disabled）；SM0610-1 流水导入（pending→running、failed→running 重试、running→failed/done）；SM0611-1 到账（unclaimed→pending_claim→approved/partially_claimed/claimed 等按已批认领合计派生）；SM0612-1 认领（pending→approved/rejected/cancelled）；SM0613-1 核销（allocated/reversed 派生）。状态变更仅通过归属操作与受约束状态机，条件更新/行锁保证并发安全（到账与认领占用、核销与反核销、公海式抢占不适用本项目）。

### 18.5 权限与数据范围（§11.5.2）

- `finance`：S1 财务经办（建计划、用量、调整、催收、预检/导入、到账、认领审批/撤销、核销/反核销、列表/详情），无 021/022/024/025/026。
- `finance_lead`（增量）：S1 全部只读、001 建计划、024 取消、021 建期间、022 关账、025/026 账户启停、028/029/030 认领复核；`fin_period/fin_adjustment/fin_allocation:update` 作为审批复核资格。默认与 finance 同时绑定使用。
- `sales`/`sales_manager`：`self_and_collab` / `self_and_subordinates`，可建催收与认领，并授 S1 只读到账/认领/应收等列表用于 B4M6-57 的数据范围验证（详见 §18.9 差异登记）；无导入/账户/期间/审批/核销权限。
- `auditor`：25 张 `fin_*` 表 `all_authorized` 只读；`org_admin` 无 `fin_*` 规则。
- 列表筛选与详情均先做对象隔离再按规则范围生成 SQL 谓词；`fill_fin_target` 对 `fin_receipt/fin_claim/fin_allocation` 推导客户与负责人（认领未审批前按入参客户及其负责人判定提交范围），不可见或不存在返回 404，不泄露是否存在。

### 18.6 Worker 与事件消费（TBD-84/85/86 A）

- `FIN_AUTO_BOOK` 默认 true（`0/false/off/no` 关闭）；Worker 入口 `hope_finance::worker::run_finance_worker(pool, now)`，应用 API 在用量登记时读取同一开关。
- 事件消费：扫描 `ct_event` 的 `installment_trigger`/`installment_pending`/`installment_adjust`/`change_effect`，以 `sys_audit(object_type='ct_event')` 为已消费游标实现幂等；计划条件按事件事实投影（撤销后旧事件不复活、新事件可复活）；`refs.required_keys` 不含当前触发键时不入账。
- 时间触发：`fixed_date` 到期日到达、`recurring_service` 周期结束日+1、`warranty` 需 `warranty_confirmed=true`、`usage` 期间开放后入账；`change_effect` 对 waiting 计划作废旧并建 `replaces` 新计划，对 booked 仅写 `change_diff` 财务待办（不二次审批、不重复建应收，TBD-86 A），新增期次建 waiting 计划。
- 逾期提醒：按逾 1/7/30 天写幂等 `desk_todo`（对象应收）；应收结清/反核销后对应清理；Worker 不依赖微服务/Redis/消息队列，沿用 PostgreSQL 事务与固定时钟。

### 18.7 私密文件下载守卫（TBD-90 A / B4-A-18）

- 迁移为 finance/finance_lead/auditor 仅授 `self` 范围 `sys_file/sys_upload` 最小规则；`apps/api/src/handlers/b2.rs::download_file` 在原有判定前调用 `hope_finance::files::guard_fin_file_download`：
  - 文件未被任何 `fin_*` 凭据列引用 → 继续按原 `sys_file:content` 规则判定；
  - 被引用且调用者为上传人本人 → 允许；
  - 被引用且调用者对至少一个引用业务行具 `read` 权限（并通过主体隔离）→ 允许并写 `sys_file.download` 审计；
  - 其余 → 统一 404 `FILE_HIDDEN`，不暴露对象是否存在。

### 18.8 金额、幂等、并发与审计

- 金额 `BigDecimal`/`NUMERIC(20,2)`，接口十进制字符串，HALF_UP 舍入到分；`quantity` 最多 6 位小数、`unit_price` 最多 2 位否则 422 `INVALID_FIELD`；禁止浮点参与金额/比例运算。
- 所有写操作校验 `Idempotency-Key`，首响应快照重放（同键返回原结果、参数矛盾拒绝覆盖）；`If-Match` 缺失 428、过期 412；对账到账认领占用、核销分配按行锁/条件更新；`trade_no` 空值允许并存（唯一索引允许 NULL）。
- 审计与业务同事务，敏感操作（调整、催收、导入、到账、认领审批、核销/冲销、期间关账、账户启停、权限种子）写 `sys_audit`，日志与审计不含敏感原文/完整账号。

### 18.9 契约差异与 S1 未决口径登记（不阻塞）

1. **TBD-77～92 与 B4-P0-1～4**：全部按 `docs/PRODUCT.md` §11 建议的 A 默认口径执行；S2（退款、开票、减免/坏账部分动作尾码）、S3（对账、账单中心、导出）未在 S1 实施，未注册对应路由。
2. **销售对到账列表只读**：§11.5.2 角色矩阵句末提示「050/075 流水列表不授销售」，但 B4M6-57 ① 断言 `S_a` 调 044/051/050 均只返回本人负责/协作客户数据；S1 按验收场景以 `self_and_collab` 只读授 `fin_receipt` 列表/详情（SQL 范围只返回与本人客户认领关联的到账），不授导入/账户/期间/审批；建议 02 在正式矩阵中明确二者口径并二选一。
3. **048 列表字段**：API-06-048 列表字段未列 `account_ref`，B4M6 场景要求 048/073 默认掩码；S1 在 048 列表补充 `account_ref` 掩码字段（仅 `field_modes=full` 明文），不改变 073 详情字段集合，待 02 确认是否纳入正式列表字段。
4. **审批来源缺失（TBD-81/83）**：S1 沿用既有 `wf_instance` 消费式模型，不新建审批创建接口；联调/验收以固定夹具写入已通过审批单（`resource/action/object_id/source_version/applicant_id/decided_by` 匹配）验证一次性消费；`B5` 模块 10 接入后替换造数方式。
5. **状态历史（TBD-78）**：不建 `sys_state_history`，状态动作历史统一落 `sys_audit`；后续若模块 15 建表再按迁移追加回填。
6. **`split_ratio` 语义**：S1 将 `split_ratio` 解释为同一期次 `conditions` 内多条拆分条件的份额（合计须为 1）；跨期次计划以各期 `amount` 合计校验合同固定金额；如 02 定义为计划级份额需在 S2 前确认。
7. **`fin_import` 重试与 `failed` 终态**：重试（`a02`）只补未成功行，统计按实际生成到账数；重试后仍无开放期的行保持失败且不建到账；终态与错误明细落 `fin_import.status/errors_id` 与误差 CSV。
8. **账户档案与初始账户**：`fin_account_profile`/`fin_bank_account` 不提供新建 HTTP 接口；账户建档仅通过 `scripts/db/b4_bank_account_init.sql` 受控执行；profile 关联只读查询 064/089。
9. **R5 角色增量**：`finance_lead` 授予 `fin_claim:sm0612-1-a01/a02/a03` 与 `fin_period/fin_adjustment/fin_allocation:update` 以满足复核资格与 030 可读核；如正式矩阵希望主管仅能复核而不能撤销，可在 S2 前收紧种子（不影响 S1 数据正确性）。
10. **客户预收跨合同抵扣（D-019）**：`PRODUCT §11.2.1` 与 §11.2.2 已明确「`claim.contract_id` 为空核销到任意合同、或非空核销到不同合同应收均属跨合同抵扣」；服务端 `ops::allocate_claim` 按此强制消费 `fin_allocation/cross_contract` 审批（无 `approval_id` → 422 `06_008_APPROVAL`），与前端更严判据统一，不存在留白。
11. **计划动作分派与取消前置（D-019）**：`/actions/fin-plan/{id}/{action}` 单入口按尾码分派入账/取消，修复 `sm0602-1-a02` 被误派到入账处理器返回 422 `06_023_STATE` 的阻断；取消前置按 SM0602-1-A02 收紧为「更高修订且已生效（`active/replaced`）的版本或合同 `terminated/void`」且无应收，`locked/draft/review` 版本不视为已生效变更。

### 18.10 已知边界与后续批次

- 未实施：S2 退款/开票/发票台账、S3 对账单与账单中心、客户财务门户、对账单 PDF/Excel 导出、线下回签登记、资金账户建档 HTTP、附件上传下载专用接口、模块 07 资产、08 提成、10 审批中心、12 智能体；以上均未注册路由或伪造接口。
- 提成重算登记、业绩归属、权益扣次等跨批衔接在 S2/B5 后按正式契约逐步接入，本轮仅保留字段与事实，不越权写他模块表。

### 18.11 测试与验证（真实 PostgreSQL 18 隔离库）

- 新增集成测试 `apps/api/tests/b4_s1_integration.rs`（3 项）：
  1. `b4_s1_plan_usage_adjust_period_and_scope`：期间建/重复/重叠与权限 403、001 校验（字符串期次/空条件/非法触发/空 required_keys/合计不符 409/重复 409）、幂等首响应重放、Worker 自动入账不重复、002 用量与重复 409/固定项 422、004 催收与销售越权、003 调整（428/审批复用 422/延期约束/正常调增与延期）、列表/详情数据范围（销售 A 仅见 C_a、销售 B 404）、022 关账与非法尾码/重复关账 422。
  2. `b4_s1_bank_import_claim_allocate_reverse_and_file_guard`：两合同计划自动入账、025/026 账户启停与权限隔离、停用账户到账 422、048/073 账户号掩码、005 预检（中文表头 3 有效+2 异常、errors_id、同摘要幂等、他角色 403）、027 导入（If-Match 428、done、重复 422、生成 3 笔到账）、006 交易号重复 409、007 认领（代付凭证 422、超额 422、他销售越权、待审不改到账状态）、028 同人复核 409/销售越权 403/主管通过后到账 claimed、008 自动核销与结清、009 部分反核销回退 partial、**预收（`contract_id=NULL`）核销到任意合同缺 `cross_contract` 审批 422 与补审批 200 核销**、跨合同核销缺审批 422 与补审批通过、050/051 销售范围过滤、058 文件下载守卫（主管/本人 200、他销售 403/404）。
  3. `b4_s1_plan_cancel_dispatch_preconditions_and_illegal_action`：`fin-plan` 单入口分派——无已生效变更 409 `06_024_GUARD`、普通财务 403、仅锁定新版本仍 409、变更生效后 `sm0602-1-a02` 取消 200 闭环（`cancelled`/`action_code=sm0602-1-a02`/`row_version+1`/同事务审计/详情可见）、取消后再入账 422 `06_023_STATE`、非法尾码 IAM 403 及穿过后处理器 422 `06_023_STATE`、`booked` 计划调 024 → 422 `06_024_STATE`。
- 迁移与回退：`scripts/db/b4_finance_rollback.sql` 纳入 `it_15_04_migration_separation_audit_rollback`；本地实测全新库 0015 升级、回退、重放幂等与二次执行无副作用；`scripts/db/b4_bank_account_init.sql` 受控建档正向与重复拒绝分支。
- 本地门禁实测（2026-12-26，真实 PostgreSQL 18 隔离库）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --all-features -- -D warnings` 通过；`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **100** 项 = 单元 **45** + 集成 **55**（b1 8 / b2 19 / b3 6 / b3_project 8 / b3_ticket 11 / **b4_s1 3**）；`python3 scripts/ci/check_docs.py` 通过；`(cd docs/requirements && sha256sum -c SHA256SUMS.txt)` 13 份全部 OK。
- 迁移自测：全新库 0015 升级成功；重复执行 `hope-migrate migrate` 无副作用；执行 `scripts/db/b4_finance_rollback.sql` 后 25 张 `fin_*` 表与 B4 规则清空，再次升级恢复；`scripts/db/b4_bank_account_init.sql` 首建成功（写 allow 审计）且重复执行被唯一约束拒绝（不建第二行、写 deny 审计、退出码非 0）。
- 兼容性适配：`b3_integration::it_03_06_first_payment_gate_and_b4_fixture` 改用 0015 正式 `fin_claim/fin_receipt/fin_period/fin_bank_account` 夹具（不再临时建表）；`b3_project_integration` 三处「无 fin_* 表」断言改为「0015 已建 25 张表且 B3 不落任何 fin_* 应收记录」；`b1_integration::it_15_04` 纳入 B4 回退演练。

## 19 B4 财务批次 S2：退款与开票（后端与契约，分支 `b4/backend-s2`）

> 依据：`docs/PRODUCT.md` §11（B4M6-24～60、TBD-77～92、P0 卡 A、§11.4.4 审批依据、§11.5.2/§11.5.3 权限与门户准入）、正式需求 02 §4、数据库详细设计 06.15～06.20 与 SM0615-1/SM0616-1/SM0617-1/SM0619-1、API 接口详细设计 API-06-010/011/012/013/020/031～034/054～059/079～084、`AGENTS.md`。分支 `b4/backend-s2` 自 `origin/b4/frontend` 最新提交 `8dde729`（含 S1 全部已验收内容与 QUALITY §22）新建；不合并 main、不打 tag、不部署。S2 范围仅 UI-06-07 退款、UI-06-08 开票与客户中心发票读取侧；S3 对账与账单中心、客户中心账单页、导出、附件、线下回签、员工代客开票及模块 07/08/10/12 未实施且未伪造接口。

### 19.1 工程结构与挂载

- `crates/finance/src/refund.rs`（010/011/031 与 SM0615-1/SM0616-1）：`create_refund`（锁认领、校验 `approved` 与可退可用余额、冻结 `frozen += amount`、写 `pending` 与审计）、`register_refund_payment`（锁退款单、`If-Match`、账户同主体且启用、四要素严格校验、`unknown` 写核实待办、同 `attempt` 核实/成功、异 `attempt` 或已成功 409 防重付、成功冻结转实退并结清待办）、`action_refund`（a01 批准、a04 重办、a06/a07/a08 取消；自审双保险 `06_027_GUARD`、审批一次性消费、取消解冻）。
- `crates/finance/src/invoice.rs`（012/013/032/033/034 与 SM0617-1/SM0619-1）：`apply_invoice_request`（客户自助申请、占用 `reserved`）、`register_invoice`（正票/红票登记、幂等不重复释放占用、红票累计校验与占用释放、原票 `partial/reversed` 更新）、`action_bill_request`（a01/a04 审批、a02 开齐守卫、a03 交付、a05/a06 撤销守卫与释放）、`action_void_invoice`（a08 仅 `valid→void`，红票作废后按剩余非 void 红票恢复原票状态并写审计）、`parse_tax_rate`/`resolve_basis_kind`。
- `crates/finance/src/portal.rs`（020 与 TBD-88 A）：`authorize_portal_fin`（`Realm::Customer` + 有效成员/站点授权 + 站点门户开放 + 客户可用 + 动作准入 `member_role='admin'` 或显式 `iam_rule`，Deny 优先且校验 `scope_spec` 客户/主体范围）、`has_contract_disclosure_pool`、`portal_invoices`（SQL 过滤所属客户 + 已交付/票面已交付 + 非 `void` + 金额披露；仅返回 6 字段真实契约）。
- `crates/finance/src/state.rs` 追加 `SM0615_1`、`SM0616_1`、`SM0617_1`、`SM0619_1`；`models.rs` 追加 `RefundReq`/`RefundPaymentReq`/`InvoiceReq`/`InvoiceLineReq`/`BillApplyReq`/`BillApplyItemReq`。
- `crates/finance/src/query.rs` 追加 6 个资源挂载（054/079 `fin-refund`、055/080 `fin-refund-payment`、056/081 `fin-bill-request`、057/082 `fin-bill-item`、058/083 `fin-invoice`、059/084 `fin-invoice-line`）；列表/详情金额列以 `::text` 返回字符串，`fin_refund.account_ref` 默认掩码（仅 `field_modes=full` 明文）。
- `apps/api/src/handlers/finance_s2.rs` 与 `routes.rs` 挂载：`POST /api/v1/staff/refunds`、`POST /api/v1/staff/refunds/{id}/payments`、`POST /api/v1/staff/actions/fin-refund/{id}/{action}`、`POST /api/v1/staff/invoice-requests/{id}/invoices`、`POST /api/v1/staff/actions/fin-bill-request/{id}/{action}`、`POST /api/v1/staff/actions/fin-invoice/{id}/{action}`、`POST /api/v1/portal/invoice-requests`、`GET /api/v1/portal/invoices`。
- `apps/api/src/middleware.rs`：对全部 `/api/v1/portal/` 响应（含 CSRF 早退错误）统一写 `Cache-Control: no-store` 与 `Pragma: no-cache`，保持 B1 既有 no-store 断言不变。

### 19.2 迁移与回退（0016，只追加）

- `migrations/20261226000200_b4_finance_s2.sql`（序号 0016）：**无表结构变更**（06.15～06.20 共 6 张 `fin_*` 表及索引/约束已在 0015 建齐）；仅追加 48 条最小权限 `iam_rule`：
  - `finance(0007)`：S2 六资源 `list/read`、`fin_refund:create`、`fin_refund_payment:create`、`fin_invoice:create`、`fin_refund` 动作 `sm0615-1-a04/a06/a07/a08`、`fin_bill_request` 动作 `sm0617-1-a02/a03/a05/a06`；开票相关规则带 `field_modes={"tax_no":"full"}`。
  - `finance_lead(0010)`：S2 六资源 `list/read`、`fin_refund` 动作 `sm0615-1-a01/a06/a07/a08`、`fin_bill_request` 动作 `sm0617-1-a01/a04/a05/a06`、`fin_invoice` 动作 `sm0619-1-a08`、`fin_refund:update`、`fin_bill_request:update`（复核资格与非申请人校验）。
  - `sales(0003)`/`sales_manager(0004)`：仅 `fin_refund:create`（`self_and_collab` / `self_and_subordinates`，TBD-82 A），严禁 `011/031/a01/a06~a08`。
  - `auditor(0008)` 的 25 表只读已由 0015 覆盖，不重复写入；`org_admin` 不授予任何 `fin_*` 规则。
- `scripts/db/b4_finance_s2_rollback.sql`：事务内仅删除本迁移追加的 48 条 `(role_id, resource, action)` 规则并删除 `_sqlx_migrations` 00200 记录；不触碰 S1 的 25 张表与其余规则，可回退后重放恢复。
- 回退演练实测（临时 PostgreSQL 18 隔离库）：0015+0016 升级两次幂等、`check-separation violations=0`；执行回退后 S2 规则由 60 条降至 S1 原 12 条、00200 记录清零；再次 `hope-migrate migrate` 恢复 60 条。

### 19.3 S2 接口与错误码要点

| 接口 | 路径/动作 | 关键口径 |
|---|---|---|
| API-06-010 | `POST /api/v1/staff/refunds` | 认领须 `approved`（否则 422 `06_010_STATE`）；可退可用 = `amount - allocated - refunded - frozen`，超额 409 `06_010_REFUND_EXCESS` 且不增冻结；锁认领原子 `frozen += amount`；返回 `refund_id`、`frozen`；`applicant_id=principal.employee_id`；`sales/sales_manager` 仅负责/协作客户范围内可申请（`authorize_target` 以认领客户/负责人判定，范围外 403） |
| API-06-011 | `POST /api/v1/staff/refunds/{id}/payments` | 必带 `If-Match`（428/412）；`attempt` 须正整数；账户须同主体且启用，否则 422 `INVALID_FIELD`；`result=success` 须与退款等额 + `paid_at`(RFC3339) + 本人 ready `proof_id` + 覆盖支付日（北京时间）的同主体开放 `period_id`，缺失/不符 422 `06_011_PAYMENT_PROOF`；`result=failed` 须 `proof_id` 或 `reference`；同 `attempt`：`unknown→unknown` 幂等返回、`unknown→success/failed` 核实更新、`pending→*` 驱动；异 `attempt` 或已有成功 409 `06_011_PAYMENT_BUSY`；`unknown` 保持冻结并写 `desk_todo(refund_payment_check)`，成功 `frozen→refunded` 并结清待办；`reference` 跨退款重复 409 `06_011_PAYMENT_BUSY`；待审/已取消等状态 422 `06_011_STATE` |
| API-06-031 与补白名单 | `POST /api/v1/staff/actions/fin-refund/{id}/{action}` | 白名单 `sm0615-1-a01/a04/a06/a07/a08`，非法尾码 IAM 403 + 处理器 422 `06_031_STATE`；`If-Match` 必需；a01 `pending→ready` 强制消费审批并落 `approval_id`；a04 `failed→ready` 须无未决尝试且核验原单批准；a06 `pending→cancelled`、a07 `ready→cancelled`、a08 `failed→cancelled` 强制消费取消审批并解冻；检查中/终态无出边 422 `06_031_STATE`；业务自审（申请人或决定人为退款申请人员工）409 `06_027_GUARD` 且审批不消费；异名收款（payee 与原付款人/客户名称均不同）须 ready 依据否则 409 `06_031_GUARD` |
| API-06-012 | `POST /api/v1/portal/invoice-requests` | 仅 `Realm::Customer`（员工会话 403）；四层准入 + `member_role='admin'` 或 `fin_bill_request:portal_create`；校验客户可用、购方抬头/税号与客户档案一致（不符 422 `06_012_BUYER_MISMATCH`）、主体有效且与合同一致、票种合法、税率 0..=1 最多 8 位、`items[].line_id` 无重复且归属当前客户/主体/生效版本、合同生效且有金额披露；按 `line_id` 升序行锁 `ct_line`，按开票口径算 `basis_amount`，`amount <= basis - 净已开 - 在途占用`，超额 409 `06_012_INVOICE_LIMIT`（details 含 `line_id`/可用/请求额）；跨合同/币种 422 `06_012_BUYER_MISMATCH`；落 `pending` 申请、明细预留 `reserved=amount`、买方快照 `{buyer_name,tax_no}`、`destination={"text":...}` 与审计；返回 `request_id`（幂等快照） |
| API-06-013 | `POST /api/v1/staff/invoice-requests/{id}/invoices` | `If-Match` 必需；正票申请须 `ready`，`net+tax=gross` 且明细合计一致否则 409 `06_013_TAX_SUM`（details 含 item_id）；`item_id` 须为申请项且原票红冲须为其原票明细；`file_id` 本人 ready、`issued_on` 落开放期间、`description≤180` 否则 422；正票校验单项/累计不超占用并释放 `reserved`（原额减已开），不改变申请状态；红票须三列及明细均为负、累计绝对值不超原票 item 与票面，超额 422 `06_013_RED_EXCESS`；红票登记后逐笔更新原票 `valid/partial/reversed` 并审计；同幂等键重放返回首响应快照且不重复释放占用 |
| API-06-032/033/034 与补白名单 | `POST /api/v1/staff/actions/fin-bill-request/{id}/{action}` | 白名单 `sm0617-1-a01/a02/a03/a04/a05/a06`；a01 批准（`pending→ready`，强制消费审批、复核占用与先票后款依据、超额 409 `06_034_GUARD`）、a04 驳回（`pending→rejected`）；a02 开齐确认（`ready→issued`，每项有效正票须开齐否则 409 `06_032_GUARD`，清零 `reserved`）；a03 交付（`issued→delivered`，须有非 void 正票否则 409 `06_033_GUARD`，写票面 `delivered_at`/`delivery` 与请求 `destination.delivery`、写申请与逐票审计）；a05 `pending→cancelled`、a06 `ready→cancelled`（已存在非 void 发票 409 `06_034_GUARD`，释放全部 reserved 并作废开票待办）；无出边/已终态 422 `06_034_STATE`；a02/a03/a05/a06 沿用原单已批 `approval_id`（见 §19.7） |
| SM0619-1-A08 | `POST /api/v1/staff/actions/fin-invoice/{id}/{action}` | 仅 `valid→void`（其余含 delivered/void 422 `06_013_STATE`）；`reason` 1～500（空/超长 422 `INVALID_FIELD`）；不改 net/tax/gross 与交付字段；红票作废后按剩余非 void 红票恢复原票状态（全 void 时 `partial→valid` A05 或 `reversed→valid` A06，仍有余票 `reversed→partial` A07 / `partial→partial` A02），写前后状态与原因审计；忽略伪造 `approval_id` 不消费审批 |
| API-06-020 | `GET /api/v1/portal/invoices` | 仅客户会话；四层准入 + `member_role='admin'` 或 `fin_invoice:portal_list`；可选 `contract_id`（须属当前客户且有金额披露，否则 422 `06_020_BUYER`）、`cursor`（`o:<offset>`，非法 400 `06_020_CURSOR`）、`limit`（1..=100，越界 422 `06_020_FILTER`）；仅返回当前客户、所属申请已交付或票面已交付、非 `void`、合同金额披露有效（`scope` 含 `amount/payment_nodes`）的票；每项严格 6 字段 `{id, invoice_no, gross(两位小数字符串), status, file_id, binding_id:null}`，不拼接他接口字段；响应 `no-store` |
| API-06-054～059/079～084 | `GET /api/v1/staff/records/{resource}[/{id}]` | 逐对象鉴权 + SQL 数据范围过滤（主体硬隔离；销售/主管按负责/协作范围）；字段与筛选严格按 API 文档；`fin-refund.account_ref` 默认脱敏（`field_modes=full` 明文）；不可见/不存在 404 不泄露 |

- 统一错误 HTTP 口径：状态/审批不符/输入规则 422；前置守卫、重复与唯一冲突 409；缺 `If-Match` 428、旧版本 412；无规则/范围外 403；不可见对象 404。S2 动作错误码统一按所属 SM 编号：`06_031_STATE/_GUARD/_EVIDENCE`、`06_032_STATE/_GUARD/_EVIDENCE`、`06_033_STATE/_GUARD/_EVIDENCE`、`06_034_STATE/_GUARD/_EVIDENCE`；自审守卫统一 409 `06_027_GUARD`（与 S1 一致）。所有写操作经 `start_write`/`finish_write_snapshot` 实现幂等首响应快照重放，同事务写脱敏 `sys_audit`。

### 19.4 状态机与派生口径

- SM0615-1 退款主单：A01 pending→ready、A02 ready→checking、A03 checking→failed、A04 failed→ready、A05 checking→success、A06 pending→cancelled、A07 ready→cancelled、A08 failed→cancelled；`checking/success/cancelled` 终态无出边（终态再调 422）。
- SM0616-1 退款付款尝试：A01 pending→unknown、A02 pending→success、A03 unknown→success、A04 pending→failed、A05 unknown→failed；`pending` 仅作为插入瞬时态，落库后为 `unknown/failed/success`；同一 `(refund_id, attempt)` 唯一，同一退款同日仅允许一个非 `failed` 尝试（`uq_fin_refund_payment_04` 部分唯一索引）以及全局仅一条成功。
- SM0617-1 开票申请：A01 pending→ready、A02 ready→issued、A03 issued→delivered、A04 pending→rejected、A05 pending→cancelled、A06 ready→cancelled；`delivered/rejected/cancelled` 终态无出边。
- SM0619-1 发票：A01 valid→partial、A02 partial→partial、A03 valid→reversed、A04 partial→reversed、A05 partial→valid、A06 reversed→valid、A07 reversed→partial、A08 valid→void；红票登记按累计金额置原票 partial/reversed；红票作废按剩余有效红票恢复；`void` 终态不可再作废/冲销，金额与交付字段保持不变只追加审计。
- 派生与联动：退款成功精确 `fin_claim.frozen -= amount`、`refunded += amount`；认领可用 = `amount - allocated - refunded - frozen` 恒等；开票申请占用 `fin_bill_item.reserved` 与申请 `amount` 一致，013 正票释放占用（原额−已开）、a02/a05/a06 清零释放；开票基数默认 `allocation`（净核销 `fin_allocation_line` 汇总），合同条款明确先票后款或显式口径时按 `effective`（`ct_line.amount`）/`receivable`（未冲销应收行净额）。

### 19.5 权限与门户准入

- 员工侧逐对象鉴权：010 以 `fin_claim` 归属目标判定 `fin_refund:create`（销售/主管仅 `self_and_collab`/`self_and_subordinates`）；011 以 `fin_refund` 归属判定 `fin_refund_payment:create`；013 以 `fin_bill_request` 归属判定 `fin_invoice:create`；动作尾码按资源 ID 加载目标后按 `action` 精确鉴权；无规则 403，处理器白名单再次拒绝未知动作码。
- 客户门户四层准入（`authorize_portal_fin`）：① `principal.realm == Customer` 且绑定 `customer_id`；② `iam_member` 有效（`active` 且未过期），若有会话站点则须 `iam_member_site` 有效且 `cms_site` 未删除/停用/回收且 `portal_policy.enabled != false`；③ `crm_customer` 未删除、未 `disabled`、未 `ended`；④ 动作准入：`member_role='admin'` 或当前成员账号/成员有效 `iam_rule` allow 命中 `fin_bill_request:portal_create` / `fin_invoice:portal_list`，Deny 优先且 `scope_spec.customer_ids/entity_ids` 覆盖目标。020 额外逐合同要求 `ct_disclosure` 未撤销且在有效期内、`scope` 含 `amount` 或 `payment_nodes`；跨客户/无归属不泄露行数与字段。
- `field_modes`：`fin_bill_request`/`fin_bill_item`/`fin_invoice`/`fin_invoice_line` 的 `tax_no` 仅 `finance`/`finance_lead` 明文；`fin_refund.account_ref` 默认掩码。

### 19.6 金额、幂等、并发与审计

- 金额统一 `BigDecimal`/`NUMERIC(20,2)`，接口十进制字符串（列表/详情 `::text`），禁止浮点；税率 `0..=1` 最多 8 位小数；金额/税额/价税合计最多 2 位小数，非法精度 422 `INVALID_FIELD`；红票三列与明细恒为负、`net+tax=gross`。
- 并发：010 锁 `fin_claim FOR UPDATE` 串行冻结；011 锁 `fin_refund FOR UPDATE` 并依赖部分唯一索引兜底防并发双成功/双未知；012 按 `line_id` 升序锁 `ct_line FOR UPDATE OF l` 后计算 `available`，避免并发超占与死锁；013 锁 `fin_bill_request` 与申请项/原票，幂等键重放不重复释放占用；a07/a08 等状态动作锁主行并校验 `If-Match`。
- 幂等：所有写接口 `Idempotency-Key` 首响应快照重放（同键同载荷返回原响应、同键异载荷 409 `KEY_CONFLICT`）；`If-Match` 缺失 428 `VERSION_REQUIRED`、旧版本 412 `STALE_VERSION`。
- 审计：退款申请/付款尝试/主单状态、开票申请/发票登记/红冲原票状态/交付（含逐票）/作废恢复均同事务写 `sys_audit`，记录对象、前后摘要与 `action_code`；不记录完整账号/凭据内容；`unknown` 付款尝试生成 `desk_todo(node_key='refund_payment_check', round_no=attempt)`，成功或重办/取消收口。

### 19.7 契约差异与 S2 口径登记（不阻塞）

1. **TBD-77～92 与 B4-P0 卡 A**：全部按 `docs/PRODUCT.md` §11 的 A 默认口径执行；S2 仅落地 `UI-06-07` 退款、`UI-06-08` 开票与客户中心发票 020，S3 对账/账单中心/客户中心账单页、导出、附件下载、线下回签、员工代客开票（TBD-82 B）及模块 07/08/10/12 未实施、未注册路由。
2. **开票口径解析（D-021）**：012 正式入参无 `basis_kind`，服务端按合同 `payment_terms/service_terms/requirements/work_scope` 可机读字段解析；白名单 `effective/receivable/allocation`，默认 `allocation`；显式传非法值 422 `INVALID_FIELD`，显式 `effective` 但合同无先票后款依据时 422；建议 02/03 在正式契约中固定可机读键名示例（当前兼容 `basis_kind/basis/invoice_basis/billing_basis` 与 `pre_invoice*/invoice_before*/invoice_first/advance_invoice/先票后款`）。
3. **审批沿用口径（D-021）**：a01/a04 与退款取消/批准强制消费新审批；032/033/034 a05/a06 与 031 a04 沿用原单 `approval_id` 核验已批且已消费，不二次消费；因 012 直造夹具可能无原 `approval_id`，原单为空且请求未显式传时放行（不伪造消费记录），请求显式传则按审批单核验，不符 422 `_EVIDENCE`；B5 审批中心接入后按正式送审链替换夹具。
4. **交付记录**：033 在 `fin_invoice.delivery` 写 `{method, recipient, evidence_ids, evidence_id, operator_id, reason, delivered_at}`，同时写入 `fin_bill_request.destination.delivery`，对申请与每张交付票写 `sys_audit`；无独立附件下载/外发接口，通知客户查看以内部门户可见性与审计事实为准（外部投递 B6）。
5. **020 字段诚实性（DIFF-B4-06/B4M6-42）**：严格按当前契约返回 `id, invoice_no, gross, status, file_id, binding_id:null`；不返回/不反算 `net/tax/tax_rate/buyer_name/tax_no/kind/original_id/issued_on`，如负责人后续批准增补再更新 TECH 与前端。
6. **销售退款申请（TBD-82 A）**：`sales/sales_manager` 仅获 `fin_refund:create` 并受认领归属数据范围约束；不授 S2 读/付款/审批/撤销；若负责人改判 TBD-82 B，仅移除种子规则并保持越权拒绝不变。
7. **权限差异观察**：`PRODUCT §11.5.2` 表格将 `sm0617-1-a05/a06` 列在 `finance` 经办、`finance_lead` 仅列 `a01/a04`，而 B4M6-41 要求「主管/财务账号分别配齐 034 与 a06」；0016 对 `finance` 与 `finance_lead` 均授 `sm0617-1-a05/a06` 以满足场景（主管同时绑 finance+finance_lead 时仍受自审与开票守卫约束），建议 02 在矩阵中明确主管是否保留撤销尾码。
8. **未知付款防重付双保险**：应用层按 `(refund_id, status IN pending/unknown/success)` 与全局 `has_success` 判定，数据库层由 `uq_fin_refund_payment_01/04` 唯一约束兜底；`reference` 非空跨退款重复返回 409 `06_011_PAYMENT_BUSY`，同一退款内允许重复引用核实场景不误判。

### 19.8 测试与验证（真实 PostgreSQL 18 隔离库）

- 新增 `apps/api/tests/b4_s2_integration.rs`（2 项）：
  1. `b4_s2_refund_payment_guards_idem_and_scope`：010 申请（缺 reason 422、成功冻结 `frozen=10000.00`、超额 409 `06_010_REFUND_EXCESS`、余额不足不增冻结）、011 待审 422、审批缺/无效 422、业务自审与决定人自审 409 `06_027_GUARD` 且审批不消费、合规批准 200 一次性消费并落 `approval_id`、无尾码权限 403、停用账户/缺要素 422、unknown 待办与异 `attempt` 409 `06_011_PAYMENT_BUSY`、同 `attempt` 未付核实→failed→a04 重办→unknown→成功；成功付款冻结转实退、幂等重放、已成功后新 `attempt` 拒付（409）；`If-Match` 428/412、销售/跨范围 403/404 与详情 `account_ref` 脱敏、记录列表/详情字段。
  2. `b4_s2_invoice_red_restore_portal_and_limits`：012 客户自助（税额/抬头/税号/重复/跨合同/额度 409/披露/员工会话 403/非法 `basis_kind` 422）、申请占用与 013 正票校验（`TAX_SUM` 409、重复 item/错项/文件未 ready/闭期/描述超长 422、幂等重放不重复释放）、032 未开齐 409 `06_032_GUARD` 与伪造审批 422、开齐后 032 200 `issued`、033 交付 200（`delivered_at`/`delivery`/逐票审计）、020 六字段/no-store/跨客户与无归属隔离、红票负数/超额 `06_013_RED_EXCESS`/累计超限/错原票 422、红冲后原票 `partial/reversed`、a08 红票作废恢复原票 `valid/partial`、作废幂等重放与伪造 approval 不消费、重复作废 422、034 撤销（a05 pending→cancelled、a06 ready→cancelled 释放 reserved、已开票 B_part 409 `06_034_GUARD`、issued 撤销 422、驳回 a04 与非法尾码双层拒绝）、交付后再次撤销 422。
- 全工作区门禁实测（2026-12-26，真实 PostgreSQL 18 临时隔离实例；含 §19.9 跨模块补齐后复跑）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --all-features -- -D warnings` 通过；`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **103** 项（单元 **45** + 集成 **58**：b1 8 / b2 19 / b3 6 / b3_project 8 / b3_ticket 11 / b4_s1 3 / **b4_s2 3**）；`python3 scripts/ci/check_docs.py` 通过；`(cd docs/requirements && sha256sum -c SHA256SUMS.txt)` 13 份全部 OK；迁移 0015+0016+0017 新建库升级两次幂等、`check-separation violations=0`、S2 0016 与 0017 回退与重放恢复实测通过（§19.2、§19.9）。
- Node 侧（本分支未改动 `apps/admin-web`/`apps/web`，相对 `b4/frontend` 零差异，仅回归确认）：`pnpm install --frozen-lockfile` 通过；`pnpm -r typecheck` 通过；`pnpm -r test` 全过（admin-web 38 文件 **292** 项、web 20 文件 **188** 项）；`pnpm -r build` 双端通过（本地 Node v22.23.4/pnpm 10.12.4，满足 `engines.node >=22.12.0`；CI 使用 Node 24 同组命令）。

### 19.9 跨模块补齐（D-023）：门户合同披露 `entity_id`/`lines` 与种子客户成员基线合同读取

- **真实联调缺口**：04 在客户中心「申请开票」联调中发现 `GET /api/v1/portal/contracts` 对本地种子客户成员 `cust_guard_demo` 返回 403（`no_matching_rule`），且门户合同列表/详情未返回开票所需的 `entity_id` 与合同标的 `lines`，页面只能降级无法填表提交（012 提交本身已可用）。
- **根因**：B3 迁移 0011 已为 `customer_member(0009)` 授予 `ct_contract:list/read/documents`，但 `apps/web/scripts/seed-local.mjs` 创建的客户成员仅写入 `iam_member`，没有 `iam_binding` 角色绑定（也无 `iam_member_site`），`load_rules` 因无绑定返回空规则导致 403；同时 `hope_contract::portal::portal_view` 仅输出 `title/revision/amount/file_ids`，列表仅输出 `id/title/contract_no`。
- **权限补齐（三道保障，均不绕过撤权）**：
  1. `migrations/20261226000300_b4_s2_portal_contract_grant.sql`（序号 0017）：幂等确保 `customer_member(0009)` 具备 `ct_contract list/read/documents` 基线规则；为「生效客户成员且账号/成员从未有过 0009 绑定记录」（含账户级绑定判断）补齐 `iam_binding`，不触碰已撤销/已过期/账户级绑定。
  2. `crates/iam/src/auth.rs` `load_rules_in`：对 `realm='customer'`、`iam_member.state='active'`、且 `iam_binding` 中不存在该成员/账号任何 0009 绑定行（包括已撤销/过期行）的种子客户成员，默认载入 `customer_member(0009)` 基线角色规则；若存在任意绑定行（含 `revoked_at` 非空）则不触发，撤销/过期/停用不绕过。
  3. `apps/web/scripts/seed-local.mjs`：种子客户成员重跑时先清理旧 `iam_binding`/`iam_member_site`，插入 `iam_member` 后补齐 `customer_member(0009)` 绑定及 `siteA/siteB` 站点授权（`iam_member_site`），并在 `fixtures` 标注。
- **门户合同契约字段（向后兼容，仅披露范围内追加）**：
  - 接口：`GET /api/v1/portal/contracts`（列表每项）、`GET /api/v1/portal/contracts/{id}`（详情），既有 `id/contract_no/title/revision/amount/file_ids` 字段与范围裁剪语义不变。
  - 门槛：仅当该合同最新有效披露 `ct_disclosure.scope` 包含 `amount` 或 `payment_nodes`（与 012 申请、TBD-88 ③ 金额类披露门槛一致）时追加 `entity_id` 与 `lines`；仅 `body` 等窄披露或未披露时不返回这两个字段（详情未披露/跨客户仍 404，列表按所属客户+披露过滤，跨客户不泄露）。
  - `entity_id`：`ct_contract.entity_id` 的 UUID 字符串，供 012 请求体 `entity_id` 直接提交。
  - `lines[]` 白名单字段（不返回 `stable_key/quote_line_id/product_id/edition_id/pricing/work_scope/version_id/created_at/updated_at/row_version/due_on` 等内部字段）：

    | 字段 | 类型 | 说明 |
    |---|---|---|
    | `line_id` | UUID 字符串 | `ct_line.id`，直接作为 012 `items[].line_id` |
    | `line_no` | 整数 | 标的行号（按 `line_no ASC, id ASC` 排序） |
    | `title` | 字符串 | 标的名称 |
    | `unit` | 字符串 | 计量单位 |
    | `qty` | 十进制字符串 | 数量（`numeric(20,6)::text`，如 `"1.000000"`） |
    | `unit_price` | 十进制字符串 | 单价（`numeric(20,6)::text`，如 `"11300.000000"`） |
    | `tax_rate` | 十进制字符串 | 税率比例（`numeric(12,8)::text`，如 `"0.13000000"`） |
    | `amount` | 十进制字符串 | 标的含税金额（`numeric(20,2)::text`，如 `"11300.00"`） |
    | `gift` | 布尔 | 是否赠送标的（金额为 0，开票表单应禁用选择） |
  - 字段掩码：沿用 `FieldModes`（`{"fields":[...],"modes":[...]}` 对齐数组）。顶层 `entity_id`/`lines`/`amount` 及行字段支持 `hidden`（移除）、`masked`（输出 `"***"`）、`full`；行级优先读取 `lines.<field>`，未配置时沿用顶层同名策略（如顶层 `amount=hidden` 同时移除 `lines[].amount`，顶层 `tax_rate` 同理作用于 `lines[].tax_rate`）。
- **回退**：`scripts/db/b4_s2_portal_contract_grant_rollback.sql` 仅删除本迁移补齐的基线绑定（按 `granted_by=本人账号` 且 `created_at=starts_at=成员 created_at` 精确匹配），保留 0011 既有基线规则与撤销/过期绑定；删除 `_sqlx_migrations` 00300 记录允许重放。
- **测试**：`apps/api/tests/b4_s2_integration.rs` 新增第 3 项 `b4_s2_portal_contract_invoice_fields_and_seed_member`：种子客户成员（仅 `iam_member`、无绑定）列表/详情 200 可读并返回 `entity_id` 与 `lines`（断言 `line_id`、`line_no`、`title`、`unit`、`qty`、`unit_price`、`tax_rate`、`amount`、`gift` 及内部字段均不存在）；仅 `body` 披露时详情仅 `title/revision`（`entity_id/lines/amount/file_ids` 均收敛）；未披露详情 404；跨客户列表不含且详情 404；账号级 `field_modes` 隐藏 `entity_id/lines` 时即使有金额披露也不返回；已有撤销绑定行时不触发基线兜底（403）。
- **迁移实测（隔离 PostgreSQL 18）**：0017 空库升级两次幂等、`check-separation violations=0`；模拟无绑定种子成员与已撤销绑定成员后执行 0017：仅无绑定成员新增 1 条绑定，已撤销成员保持 revoked，基线规则仍 3 条；回退脚本删除回填绑定（revoked 保留）并删 00300 记录；再次 `hope-migrate migrate` 重新补齐 1 条有效绑定并恢复记录。

## 20 B4 S3 对账与账单中心（D-024）

### 20.1 范围与接口（分支 `b4/backend-s3`，基于 `b4/frontend-s2` `c4052df`）

- 落地 API-06-014 生成对账单（含替代草稿）、API-06-015/016 客户账单清单与明细、API-06-017 客户提交异议、API-06-018 客户确认、API-06-035/036/037 对账单定版/解决异议/替代、API-06-038/039 异议接办/解决，以及记录列表/详情 API-06-060～063、085～088（`fin_statement`/`fin_statement_line`/`fin_dispute`/`fin_statement_action`，金额列 `::text` 输出十进制字符串）。
- **API-06-019 凭据清单维持 404**（TBD-89）：不注册路由、不新增绑定表/列、不伪造 `binding_id`；`/api/v1/portal/statements/{id}/documents` 由框架返回 404。
- **明确不做**：对账单 PDF/Excel 导出、附件上传下载、线下回签登记、员工代客确认、对账逾期提醒 Worker；不触碰模块 07/08/10/12；037 参数化白名单仅 `sm0621-1-a05/a06/a07`。
- 状态机追加 `SM0621_1`（A01 draft→published、A03 disputed→published、A05 published→replaced、A06 disputed→replaced、A07 confirmed→replaced；A02/A04 为无 action 行自环，分别由客户 017/018 驱动）与 `SM0623_1`（A01 open→processing、A02 processing→resolved）。

### 20.2 对账单生成与核算口径（014）

- 范围：`entity_id + customer_id + currency + [starts_on, ends_on] (+ contract_id)`，全日期口径为北京时间自然日（`(ts AT TIME ZONE 'Asia/Shanghai')::date`）；`contract_id` 为空表示跨合同汇总（仅同客户/主体/币种/区间）；`previous_id` 为替代草稿。
- 期初：区间起点前一日按来源事件重算 `Σ应收本金 + Σ调整 − Σ净核销`；若同范围存在 `ends_on < starts_on` 的上一已发布/异议中/已确认版本，则要求其 `closing` 与重算期初一致，否则 422 `06_014_STATEMENT_GAP`；无上期以「区间起点前历史余额」口径在 `summary.basis` 标明。
- 区间发生：`accrued`=区间内触发应收本金；`adjusted`=区间内生效调整 `delta`；`allocated`=区间内净核销（正向−反核销）；`closing = opening + accrued + adjusted − allocated`；同时按截至 `ends_on` 的独立累计重算期末，二者必须相等，且非发票明细行合计必须等于 `closing − opening`，不平/重复流水 422 `06_014_STATEMENT_GAP`。
- `advance`（期末预收）：期末前已批准认领的 `Σ GREATEST(amount − allocated − refunded, 0)`（不扣减冻结中退款；限定合同时仅计该合同认领）；`overdue`（期末逾期）：截至 `ends_on` 已触发且 `due_on < ends_on`、按事件重算未收 > 0 的应收合计。
- 明细行（按来源事件时间、编号、ID 稳定排序，写入 `fin_statement_line` 不可变快照）：`ar`=区间触发应收（`ar_no`，正）+ 区间生效调整（`ref_no`，可负）；`fund`=区间净核销（`allocation_no`，金额取对期末未收的影响方向，正向核销为负、反核销为正；仅归属本客户核销，不引入公共资金池他客户流水）；`invoice`=区间内非作废发票（`invoice_no`，作废票不列，不参与未收等式）。
- 冲突与替代：无 `previous_id` 时同主体/客户/币种/合同区间与未替代对账单（draft/published/disputed/confirmed）重叠返回 409 `06_014_GUARD`，引导使用替代新版；`previous_id` 锁旧版 `FOR UPDATE`，要求旧版为 published/disputed/confirmed、主体/客户/币种/区间/合同一致且尚无子版本，`revision = old.revision + 1` 并沿用 `statement_no`；新草稿生成后旧版保持原状态（双空窗防护从草稿阶段开始）。

### 20.3 人工流转与替代（035/036/037/038/039）

- 统一要求：`If-Match` 必填（缺失 428 `VERSION_REQUIRED`、过期 412 `STALE_VERSION`）；`Idempotency-Key` 重放返回首响应快照、同键异参 409 `KEY_CONFLICT`；`reason` 1..500（036/039 另需 `conclusion` 1..1000）；`evidence_ids` 逐件校验归属当前账号且 ready（失败 422 `06_0xx_EVIDENCE`）；同事务写 `sys_audit` 并返回 `history_id`，不删改历史凭据。
- 035 `sm0621-1-a01`（定版发布=复核）：draft→published，复核等式后写 `issued_at=now`、`confirm_by=北京时间自然日+7 天`、`reviewer_id=当前员工`，写 `fin_statement_action(action='publish')`。
- 036 `sm0621-1-a03`（解决异议）：disputed→published；存在 `open/processing` 异议或等式不平返回 409 `06_036_GUARD`；写 `action='resolve'` 凭据，审计含 `conclusion`/`reason`。
- 037 `sm0621-1-a05/a06/a07`：先锁旧版校验状态边，再强制要求存在 `previous_id=旧版.id`、`revision>旧版.revision`、状态为 published/disputed/confirmed **且已有 `publish` 凭据**的新版，否则 409 `06_037_GUARD`（确保「先发布新版再替代旧版」）；成功后旧版→replaced，写 `action='replace'` 凭据与审计（含新旧版本链、`replaced_confirmed=true/false`），不删除旧版确认/异议/待办历史；`approval_id` 显式传入时按 `fin_statement` 绑定核验消费，否则不伪造审批。权限种子：`finance` 授 a05/a06/a07（a07 默认闭环），`finance_lead` 仅增量授 a07；`sales/sales_manager` 不授任何对账单/异议读写。
- 038 `sm0623-1-a01`（接办）：open→processing，校验 `line_id` 属于非草稿账单版本，写 `owner_id=当前员工`；039 `sm0623-1-a02`（解决）：processing→resolved，写 `decision=conclusion`、`resolved_at=now`，关闭该异议 `desk_todo`，审计含结论与原因。

### 20.4 客户门户权限、可见性与确认/异议（015～018）

- 四层准入沿用 `authorize_portal_fin`：realm=customer + 有效 `iam_member`/站点 + 客户未删除/停用/终止 + 动作准入（`admin` 或账号/成员级显式规则：015 `fin_statement:portal_list`、016 `fin_statement:portal_read`、017 `fin_dispute:portal_create`、018 `fin_statement:portal_confirm`，相互不隐含；不改共享 `customer_member` 全局允许）。
- 逐单披露复核（在角色/规则之外必过）：015/016/017/018 对 `contract_id` 非空账单要求当前成员有效 `ct_disclosure`（未撤销、`granted_at<=now`、`scope` 含 `amount` 或 `payment_nodes`）；`contract_id IS NULL` 的跨合同汇总仅 `member_role='admin'` 或显式客户法人级 `portal_read`（`scope_spec.customer_ids` 明确含当前客户）可见。不满足、草稿、跨客户、不存在统一 422 `06_016_STATEMENT_HIDDEN`，不返回任何金额/内部字段。
- 015：仅 `published/disputed/confirmed/replaced`；`entity_id` 查询必须属于当前客户的合同主体否则 422 `06_015_STATEMENT_SCOPE`；`starts_on/ends_on` 按区间重叠过滤；每项严格八字段 `id/statement_no/chain_key/revision/entity_id/currency/closing/status`，`closing` 为十进制字符串；偏移游标 `o:<n>`，`limit` 默认 20、1..100；门户中间件 `Cache-Control: no-store`。
- 016：严格字段白名单 `statement_no/chain_key/revision/opening/accrued/adjusted/allocated/closing/advance/overdue/lines/row_version`；`lines[]` 仅 `seq/line_id/kind/source_no/amount`（`source_no` 仅公开业务单号并截断至 64 字符，不含内部 ID/账号/资金池流水）；响应带 `row_version`（ETag 可作后续 `If-Match`）。
- **版本链标识（D-025）**：`fin_statement.chain_key`（UUID，NOT NULL）取链根版本 `id`，同链所有替代版本共用，新建时 `chain_key=自身 id`、替代时继承旧版 `chain_key`；与同链共用的 `statement_no` 一起下发，用于同主体多链并存时按 `chain_key`/`statement_no` 精确匹配新版，禁止仅按 `entity_id`+更高 `revision` 跨链切换。
- 017：仅 published/disputed 可提异议（confirmed/replaced 422 `06_017_STATE`）；锁父账单行串行化；行须属于本版；当前行累计争议（含历史）不得超行金额绝对值否则 422 `06_017_DISPUTE_EXCESS`；不改余额；首笔异议 published→disputed 并使 `row_version+1`，disputed 上追加异议（A02 自环）不改父版本号；写 `fin_dispute(open)`、生成客户对接负责人 `desk_todo(object_type='fin_dispute', node_key='dispute_handle')`、写异议与账单流转审计；`If-Match` 对应父账单版本。
- 018：校验顺序锁定为 **可见性 → 旧版/更高已发布版本或 `body.revision != 本版.revision` 返回 **HTTP 409** `06_018_OLD_REVISION` → `If-Match` 428/412 → 未决异议 **HTTP 409** `06_018_DISPUTE_OPEN` → 非 published 状态 422 `06_018_STATE` → 确认**；存在更高 published/disputed/confirmed 版本（替代窗口）或已 replaced 的旧版即使 `If-Match` 过期也优先 `OLD_REVISION`，防双空窗误确认。`06_018_OLD_REVISION` 错误响应顶层 `details` 携带当前调用客户**本链可见范围**内最新版本：`{chain_key, statement_no, latest_revision, latest_statement_id, revision, statement_id}`（`latest_*` 与短名互为别名，便于前端精确定位同链新版；跨客户/不可见仍优先 422 `06_016_STATEMENT_HIDDEN`，不含 `details`；`06_018_DISPUTE_OPEN` 保持 409 且不带定位详情）。成功写 `fin_statement(status=confirmed, row_version+1)` 与 `fin_statement_action(action='confirm', actor_id=客户账号)`，审计算术码 `sm0621-1-a04`，返回 `action_id/acted_at`。
- 087 受控字段（D-025）：`GET /api/v1/staff/records/fin-dispute/{id}` 详情补 `reason`、`decision`；按 `iam_rule.field_modes` 逐字段判定——`full` 返回全文，`hidden` 省略字段，`masked` 或缺省（未显式授 full）按首字符+`***` 掩码；跨客户/超范围沿用对象鉴权 404 `06_087_HIDDEN`（不返回掩码或全文）。迁移 00500 为 `finance/finance_lead/auditor` 的 `fin_dispute:read` 规则种子 `full`。

### 20.5 迁移、回退与验证

- 迁移 `migrations/20261226000400_b4_finance_statement.sql`（在 0015～0017 之后）：仅追加权限种子——`finance(0007)` 四资源 list/read + `fin_statement:create` + 全部 SM0621/SM0623 尾码，`finance_lead(0010)` 四资源 list/read + `sm0621-1-a07`；表结构沿用 0015 的 `fin_statement`/`fin_statement_line`/`fin_dispute`/`fin_statement_action`。
- 回退 `scripts/db/b4_finance_statement_rollback.sql`：删除 0007/0010 在四资源上的 S3 规则（保留 0015 的 auditor 规则与全部业务/审计数据），删除 `_sqlx_migrations` 版本 20261226000400；无 DDL 破坏性变更。
- 迁移 `migrations/20261226000500_b4_finance_statement_contract_fix.sql`（D-025，联调契约补齐）：`fin_statement` 增加 `chain_key uuid NOT NULL`（递归 CTE 按 `previous_id` 回填链根 id，建索引 `ix_fin_statement_chain_key(chain_key, revision)`）；为 `finance/finance_lead/auditor` 的 `fin_dispute:read` 规则种子 `field_modes={fields:[reason,decision],modes:[full,full]}`。回退 `scripts/db/b4_finance_statement_contract_fix_rollback.sql`：删索引/列、恢复上述规则 `field_modes={}`、删 `_sqlx_migrations` 版本 20261226000500。
- 测试 `apps/api/tests/b4_s3_integration.rs`（4 项，真实 PostgreSQL 18 隔离库 + 固定时钟 2026-01-05T02:00Z）：① 014 生成/账务等式与严格响应、记录列表筛选与游标、草稿客户不可见、035 If-Match/幂等/审计/发布凭据、015/016 字段白名单/no-store/披露、成员权限点分离、跨客户不泄露、015 超授权法人 422、019 404；② 017 If-Match/非法行/幂等/同键异参/累计争议边界、待办与审计、018 未决异议 409、038/039 权限/If-Match/幂等/待办收口、036 守卫与结论校验；③ 替代无双空窗（新版未发布 037 409、发布后窗口旧版 018 409 OLD_REVISION 且旧版仍 published、新版确认与幂等、旧版替代链审计、a05/a06/a07 权限白名单与 `replaced_confirmed`、历史确认/异议凭据保留、跨客户隐藏）；④ 同主体同客户两条合同链同时存在 V2 时 `statement_no`/`chain_key` 精确区分、`OLD_REVISION.details` 分别指向本链新版、跨客户不可见且不泄露链标识/金额/定位详情、087 `reason`/`decision` 字段权限（finance/lead/auditor 全文、masked 掩码、缺省掩码、hidden 省略、客户范围隔离 404 `06_087_HIDDEN`）。
- 本地门禁实测（2026-12-26，隔离 PostgreSQL 18）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --workspace` 全绿 **107** 项（单元 45 + 集成 62，含 b4_s3 4）；`python3 scripts/ci/check_docs.py` 与 13 份校验和通过；迁移 0018/0019 空库升级两次幂等、00500 回退与重放、`check-separation violations=0`；Node 门禁回归通过（`pnpm install --frozen-lockfile`、`pnpm -r typecheck`、`pnpm -r test`、`pnpm -r build`，相对 `b4/frontend-s2` `c4052df` 前端零改动）。
- 本分支不改前端与模块 07/08/10/12。

### 20.6 联调契约补齐（D-025，`b4/backend-s3` 追加提交）

- **015/016 版本链定位**：新增下发 `statement_no`（同链共用）与 `chain_key`（链根 id，同链共用；不同合同链不同）；披露范围与 `source_no`/金额掩码口径不变，不新增其它字段。
- **06_018_OLD_REVISION 定位详情**：**HTTP 409**；错误体顶层 `details={chain_key, statement_no, latest_revision, latest_statement_id, revision, statement_id}`，仅返回当前客户本链可见范围内的最新已发布/异议中/已确认版本；对已 replaced 或存在更高已发布版的旧版，即使 `If-Match` 过期也先返 `OLD_REVISION`；跨客户/不可见仍优先 422 `06_016_STATEMENT_HIDDEN` 且不带 `details`。`06_018_DISPUTE_OPEN` 同为 **HTTP 409**（无 `details`）。
- **087 受控字段**：`fin_dispute` 详情返回 `reason`/`decision`，按 `field_modes` 控制 `full`/`masked`/`hidden`（缺省按 masked）；跨客户/超范围 404 `06_087_HIDDEN` 不返回任何内容。
- 边界说明：`ApiError` 新增可选 `details`，仅在 `error_envelope` 存在时序列化为顶层 `details` 字段，其余错误响应结构不变，前端可忽略。

## 21 B5 S0 基座与 S1 模块 10 审批中心（D-026）

### 21.1 范围与分支

- 分支 `b5/backend`，自远端 `b5/scope`（`4ee0e3b`）新建，只在本分支写入；范围依据 `docs/PRODUCT.md` §12 与追踪矩阵模块 10/11/12 章节。
- 负责人已确认（D-026）：**补口口径全按 02 建议 A**——10 个 API 补口（`API-10-053～056`、`API-12-088～093`）与 5 项 P0 非破坏只读补字段（S07/S09/S13/S14/S15）全部纳入 B5 范围；**模块 07/08 不并入 B5**，顺延后续批次。
- 本轮实现 B5-S0 基座与契约准备 + B5-S1 模块 10 审批中心后端。模块 11/12 本轮只落 S0 表结构、权限目录/角色种子与审批绑定登记，接口与页面能力随后续 S2/S3 实现；5 项 P0 只读补字段按建议 A 纳入 B5 契约口径，随模块 11/12 接口落地，本轮不宣称完成。
- 与正式需求/范围稿的差异：① 已发布迁移（0001～0018、00500、B3 project-patch）一字未改，B5 全部只追加新迁移；② 回退按 TBD-95 保留 `wf_instance` 新增可空列不删，避免丢失已写入数据；③ 模块 10 权限点按正式编号 `api.10.001～056` 落目录，resource 取归属表名（`wf_template`/`wf_version`/`wf_simulation`/`wf_instance`/`wf_task`/`wf_delegation`/`wf_execution` 等），模块 11/12 权限点 resource 统一 `kb`/`ai`、action 为正式编号 `api.11.xxx`/`api.12.xxx`；④ 03-027/029、05-038 旧测试中依赖 `approval_id` 直达状态的分支已改为「送审进 `review`/`pending` → 模块 10 审批 → 批后执行器消费并推进」，属 B5-S0 堵口要求，不改变 B1～B4 已验收业务语义。

### 21.2 迁移与回退（只追加）

- 新增 5 个迁移（共 51 张新表 + `wf_instance` 增量改列，另含角色与权限种子）：
  - `migrations/20261227000100_b5_s0_workflow.sql`：`wf_template`/`wf_version`/`wf_node`/`wf_edge`/`wf_simulation`/`wf_step`/`wf_delegation`/`wf_task`/`wf_action`/`wf_attachment`/`wf_cc`/`wf_pause`/`wf_execution` 13 张表；`wf_instance` 追加 `version_id/dept_id/prior_id/ended_at` 与 3 个外键、4 个索引；**U4 在途唯一预检**：建唯一索引前用 `DO $$` 统计 `state IN ('processing','return','paused')` 按 `(resource,object_id,source_version,action)` 的重复组，命中即 `RAISE EXCEPTION ... ERRCODE '23505'` 中止迁移并输出冲突键清单，不静默改历史或删数据；无重复时建部分唯一索引 `uq_wf_instance_04`。
  - `migrations/20261227000200_b5_s0_base.sql`：跨批基座 `sys_connection`/`sys_attachment`/`sys_event`/`sys_consume`（含 Worker 租约 `locked_by/locked_until/attempts/next_retry_at/last_error` 与部分索引）。
  - `migrations/20261227000300_b5_s0_knowledge.sql`：15 张 `kb_*` 表（`kb_embedding` 按 TBD-102 A 不建）。
  - `migrations/20261227000400_b5_s0_ai.sql`：19 张 `ai_*` 表。
  - `migrations/20261227000500_b5_s0_permissions.sql`：19 个 B5 角色（`wf_*` 7、`kb_*` 5、`ai_*` 7）与 539 条 `iam_rule` 种子（每角色独立 `INSERT ... WHERE NOT EXISTS`，可重复执行）。
- 回退脚本 `scripts/db/b5_s0_rollback.sql`：删除 U4 与新增索引、`wf_instance` 三个新外键（保留新增列，TBD-95）；删除 B5 角色与规则；逆序删除 51 张新表；删除 5 条 B5 `_sqlx_migrations` 记录；不触碰 B1～B4 任何表/规则/迁移记录。为保持 B1 回退集成测试兼容，`scripts/db/b1_remediation_rollback.sql` 在 DROP `wf_instance` 前追加清理 B5 外键、B5 新表与 B5 迁移记录。
- 演练实测（隔离 PostgreSQL 18，`hope` 库）：空库升级通过（219 表、19 个 B5 角色、539 条规则、`uq_wf_instance_04` 存在、5 条 B5 迁移记录）→ 执行 `b5_s0_rollback.sql` 成功（表 219→168 即 −51、B5 角色 19→0、B5 迁移记录 5→0、`wf_instance` 4 个新列保留、唯一索引已删）→ 重新迁移成功（表 168→219、角色 19、规则 539、索引恢复、迁移记录 5）。U4 预检实测（`hope_u4` 库）：预置 2 条同键 `processing` 记录后执行迁移命中 `23505` 中止，`wf_instance` 保留 2 条重复数据且未创建 `uq_wf_instance_04`（`pg_indexes` 计数 0）。
- 迁移账号与运行账号分离沿用既有约定（`hope_migrator` 执行 DDL，`hope_runtime` 仅 DML）；B5 未新增任何运行账号 DDL 权限。

### 21.3 权限目录与角色种子

- `crates/core/src/permissions.rs` 新增 `B5_PERMISSIONS` 222 项（模块 10 共 56 项 = 52 正式 + 4 补口；模块 11 共 73 项；模块 12 共 93 项 = 87 正式 + 6 补口），与 `B1_PERMISSIONS` 536 项取并集，目录总计 758 项；`catalog()`/`find_by_api_id`/`find_by_code` 合并检索，不丢任何既有码（单测断言 B1 536 + B5 222 = 758 且权限码唯一）。
- 模块 10 正式编号 `api.10.001～056` 全部落目录；补口 `api.10.053～056` 与 `api.12.088～093` 按建议 A 纳入。B5 角色种子共 539 条规则，仅授予本模块资源与动作，无 `*` 通配；`wf_admin`/`wf_supervisor`/`wf_applicant`/`wf_approver`/`wf_designer`/`wf_tester`/`wf_reviewer` 权限按职责分离（编制与发布分属 `wf_designer` 与 `wf_reviewer`）。

### 21.4 审批绑定白名单与快照（TBD-93/94）

- `crates/iam/src/binding.rs` 新增 `ApprovalBindingSpec` 静态白名单（`APPROVAL_SPECS`）与 `spec_for`/`canonical_action`/`snapshot_for`/`compare_snapshot_fields`/`mark_consumed`：
  - 合同版本 `ct_version`、合同变更 `ct_change`、工单商务确认 `svc_charge` 与 B5 新资源（`kb_revision`/`ai_version`/`ai_operation`/`ai_egress`）声明必填快照字段（合同版本：`fixed_amount/net_amount/tax/discount/parties/payment_terms`；合同变更：`delta/kind/old_id/new_id/impact`；工单收费：`amount/scope/ticket_id/line_id`；其余按范围稿），并声明 `binding_action`、`allowed_actions`、送审目标态、消费动作、批后执行命令与自审/复核资格口径；B1～B4 旧资源保留白名单登记（快照字段在后续批次补齐）。
  - 快照逐字段比对：数字/数字字符串按 `BigDecimal` 数值规范化比较（`100` 与 `100.00` 等价），其余按 JSON 深度相等；任一字段缺失或不一致即拒绝，禁止只比四元组。
  - `mark_consumed` 是唯一更新 `wf_instance.consumed_at/consumed_by` 的入口（条件更新 `WHERE consumed_at IS NULL`，重复消费返回冲突）；消费方不再直接写该两列，`crates/crm/src/crm.rs` 与 `crates/settings/src/service.rs` 已改为调用 `mark_consumed`。
  - `validate_approval_readonly`（只读校验：白名单 + 对象/动作/源版本/申请人/复核人非申请人且具备复核资格 + 逐字段快照）与 `consume_approval`（只读校验 + `mark_consumed`）拆分；旧 `validate_approval` 委托 `consume_approval` 保持 B1～B4 语义。

### 21.5 跨模块堵口（03-027/029 与 05-038）

- 合同 03-027/029（`crates/contract/src/service.rs`）：删除凭 `approval_id` 直接跳 `locked`/`signing` 并消费审批的分支；携带 `approval_id` 时仅调用 `validate_approval_readonly` 做白名单+快照+复核校验，送审统一只进入 `review`；审批通过后由模块 10 批后执行器 `contract.version.approve`/`contract.change.approve` 校验原单 `row_version` 与状态、更新原单并 `mark_consumed`，防止小额批准执行大额或直达生效/报价。
- 工单 05-038（`crates/ticket/src/defs.rs`）：删除凭 `approval_id` 直达 `offered` 并消费审批的分支；`approval_id` 仅只读校验，送审固定进入 `pending`；批准后由执行器 `ticket.charge.approve` 推进 `offered` 并 `mark_consumed`。
- 对应测试：`b3_integration`/`b3_project_integration` 中 03-027/029 用例改为「正常送审进 review → 模块 10 审批 → 执行器 locked/signing」；`b3_ticket_integration` 新增 05-038 携带有效 `approval_id` 断言：返回 `pending` 且审批单 `consumed_at` 仍为空。

### 21.6 模块 10 审批中心（56 API、8 组状态机）

- 新增 crate `hope-workflow`（`crates/workflow`：`defs.rs` 状态机边、`service.rs` 写服务、`query.rs` 查询与行范围收敛）；处理器 `apps/api/src/handlers/workflow.rs` 注册 56 项 API（52 正式 + 4 补口 `API-10-053～056`）：
  - 模板与版本：`001` 创建模板、`002` 编制版本、`003` 模拟审批、`004` 发布（复核人与编制人分离、模拟通过且未过期、匹配优先级冲突校验）、`005` 预览路径、`015/016` 模板启停、`017/018/019` 版本紧急暂停/停用/恢复；
  - 实例与办理：`006` 提交审批（白名单、原单版本、在途唯一、快照固化、附件）、`007` 审批决定（禁止自审/同自然人回避、委托实时复核、办理前逐字段快照核对防「批 100 执 99999」、会签 `all`/或签 `any`、驳回/退补、批后执行）、`008` 转交/加签、`009` 限时委托（禁止向本人与转委托链）、`010` 申请人撤回、`011` 补正（关键字段变化须重提）、`012` 核实执行项、`013` 重试执行（`unknown` 结果先核实）、`014` 本人待审批（含 S01 补字段与委托失效 409）、`020/021` 挂起恢复/终止、`050` 催办；
  - 补口与记录：`053` 撤销限时委托（`sm1008-1-a03/a04`）、`054` 本人抄送箱、`055` 抄送已读幂等（SM1012-1）、`056` 按原单查询审批；`022～049` 14 类资源记录列表/详情（`wf-template` 等）及 `051` 版本编辑器回显、`052` 我的申请；
  - 状态机 8 组：`SM1001-1`（模板启停）、`SM1002-1`（版本草稿/发布/暂停/停用/恢复）、`SM1006-1`（实例草稿/处理中/退补/挂起/通过/驳回/撤回/终止 13 边）、`SM1007-1`（附件状态枚举）、`SM1008-1`（委托计划/生效/到期/撤销 4 边）、`SM1009-1`（任务待办/完成/转交/失效）、`SM1012-1`（抄送已读派生）、`SM1014-1`（执行 pending/running/success/failed/unknown 7 边）。
- 关键一致性：提交与审批决定在短事务内行锁/条件更新；`uq_wf_instance_04` 保证同原单版本动作在途唯一（重复提交 409 `10_006_APPROVAL_DUP`）；写操作统一幂等键与 `If-Match`（缺 428/旧 412）；批后执行器仅执行白名单命令（`contract.version.approve`/`contract.change.approve`/`ticket.charge.approve`），校验原单 `row_version`、状态与快照后更新原单并 `mark_consumed`，执行失败落 `failed` 保留重试/核实入口。
- 逐对象鉴权与脱敏：`query.rs` 对 14 类 `wf-*` 资源做行范围收敛（宽权限全量，其余仅本人/申请人/办理人/受托人相关），申请人与审批人姓名按首字符+`**` 掩码；`records.rs` 对 `wf-*` 资源分派到 `hope_workflow::query`；日志与错误响应不输出敏感字段或内部 SQL。

### 21.7 测试与门禁

- 新增集成测试 `apps/api/tests/b5_s1_workflow_integration.rs`（4 项，真实 PostgreSQL 18 隔离库 + 固定时钟）：① 模板/版本/模拟/发布（编制人自发布 409、路径歧义 409、缺结束节点 422、编辑器回显、模板启停与版本暂停/恢复/停用、14 类记录列表与详情、筛选/游标错误）；② 提交/会签/禁止自审/快照防篡改/执行成功与原单 locked/审批单消费/催办状态/按原单查询与逐对象隐藏；③ 或签/驳回/退补与关键字段变化拒绝/撤回/转交与加签/优先级切换；④ 委托与转委托链拒绝/委托生效与撤销后拒绝/抄送与已读幂等/执行失败重试与 `unknown` 核实/版本暂停恢复终止/无人可审挂起与恢复失败。
- 全量门禁（2026-12-27，隔离 PostgreSQL 18，本地）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **116** 项（单元 49 + 集成 67，其中 B5 集成 4、b1 8、b2 19、b3 6、b3_project 9、b3_ticket 11、b4_s1 3、b4_s2 3、b4_s3 4）；`python3 scripts/ci/check_docs.py` 与 `docs/requirements/SHA256SUMS.txt` 校验通过。
- 已知未完成/顺延：模块 11/12 接口与页面未实现（仅表、权限、契约登记）；5 项 P0 只读补字段待模块 11/12 接口实现时落地；B5 S2/S3 及 05 独立验收未执行；Worker 侧 `wf_execution` 异步轮询/重试队列本轮仅保留表结构与执行记录，未新增独立 Worker 循环（同步白名单命令在事务内执行，失败保留重试/核实接口）。

### 21.8 B5-S1 前后端联调后端缺陷整改（b5/backend）

- **If-Match 版本强制（P0-1）**：`apps/api/src/handlers/workflow.rs` 的 `require_if_match` 由「仅判存在」改为解析正整数版本（缺 428 `VERSION_REQUIRED`、非法 422 `INVALID_FIELD`），版本值下传 `hope_workflow::service`；所有带 `If-Match` 的写接口（002 创建版本对模板、003 模拟、004 发布、007 决定、008 转交/加签、010 撤回、011 补正、012 核实、013 重试、015/016 模板启停、017/018/019 版本流转、020/021 恢复/终止、050 催办、053 撤销委托、055 抄送已读）在锁定/校验状态后比对版本并以 `WHERE id = $1 AND row_version = $expected` 条件更新，不匹配返回 412 `STALE_VERSION`（`details.current_row_version`）；状态类冲突（409/422）先于版本冲突返回以保持既有业务码语义。
- **本人待办详情 044 与行范围（P0-2/P0-3）**：`crates/workflow/src/query.rs` 在可见性判断前为 `wf_task` 经 `wf_step` 补齐 `instance_id`（列表 `enrich_task` 同步返回），非宽权限办理人可正常读取本人任务详情；`/records/*` 鉴权不再把 403 包装成 500 `INTERNAL`，无权限返回 403、行范围不满足返回 `10_0xx_HIDDEN`；同时修复非宽权限 `scope_clause` 与 `push_bind` 占位符拼接导致的 SQL 语法 500（改为 `{acct}`/`{emp}` 令牌逐段绑定）、`wf_edge` 范围子句、`wf_node`/`wf_edge`/`wf_simulation` 详情归属查询及 `wf_task?instance_id=` 过滤。
- **012 结果核实闭环（P0-4）**：`verify_execution` 仅接受 `state='unknown'`（`running`/`success`/`failed`/`pending` 一律 422 `10_012_STATE`）；`evidence_id` 校验 `sys_file` 存在且 `status='ready'`（不存在/隔离/失效返回 409 `10_012_PROOF_CONFLICT`，不再触发外键 500）；按 `verifier_spec` 注册真实结果核实器（`contract_version_verifier` 核对 `ct_version.state='locked'` 与 `approval_id`、`contract_change_verifier` 核对 `ct_change.status='signing'` 与 `approval_id`、`ticket_charge_verifier` 核对 `svc_charge.status='offered'` 与 `approval_id`），凭据与真实结果/归属冲突返回 409 `10_012_PROOF_CONFLICT`，无凭据且业务未办按 A06 落 `failed`，已办按 A04 落 `success` 并回填规范 `business_ref`（`<resource>:<object_id>`）；`business_ref` 超过 120 字返回 422 `INVALID_FIELD`。
- **run_execution 的 unknown 分支（P0-4）**：`unknown` 状态冻结，执行器不再自动重跑；重试进入 `running` 后若原单已处于目标状态但 `approval_id` 归属不明（或声明命令未注册处理器），落 `unknown` 并记录 `last_error`，交由 012 核实；明确未办理仍落 `failed`，原单已由本审批完成则幂等成功。
- **018 paused→disabled 与权限映射（P1-5）**：`version_action` 按锁定行状态解析 SM1002-1 边：`published→disabled` 走 A03、`paused→disabled` 走 A04，非法状态分别返回 `10_017_STATE`/`10_018_STATE`/`10_019_STATE`；处理器将尾码 `sm1002-1-a04` 别名与 `sm1002-1-a03` 统一映射至权限点 `api.10.018`（权限目录与角色规则无需新增权限点，TBD-61 固定尾码 a03 承载 A03/A04），审计按实际执行边码记录。
- **013 返回值与同步执行决策（P1-6）**：`retry_execution` 响应 `row_version` 改为读取 `run_execution` 执行后的库内最新值；`attempts` 单次重试仅增加一次（A02 计数，执行器在 `running` 态不重复累加）。**同步执行决策**：S1 白名单仅 3 个本地单行 DB 命令（合同版本锁定、合同变更签署、工单商务报价），无外部网络调用，单次执行耗时与持锁时间可控，保留请求事务内同步执行以保证审批通过后结果立即可见与幂等；风险为事务持锁时间随命令耗时增长，后续如引入外部/跨模块慢命令，必须在启用前迁移至独立 Worker 异步执行（表结构已预留 pending/running/failed/unknown 与 attempts），本轮不改异步架构。
- **002 节点字段与发布必审节点（P1-7）**：按 PRODUCT §12.5.2 UI-10-01 契约补齐，`NodeReq` 兼容接收 `name`（可选，缺省回填节点 code；提供时须 1～100 字）与 `field_modes`（可选对象，键须属于 `form_spec` 声明的字段码，取值 `full`/`masked`/`hidden`），持久化到 `wf_node.name`/`wf_node.field_modes` 并在 051 编辑器回显；违规返回 422 `10_002_GRAPH_INVALID`。模拟对「至少 1 个 `approve` 节点」给出未通过项，发布接口强制校验至少 1 个 `approve` 节点（否则 422 `10_004_GRAPH_INVALID`），草稿仍允许保存。
- **052 游标与 050 冷却/串签（P2-9/P2-10）**：052 我的申请游标改用 `created_at`（与 SQL 过滤排序字段一致），避免 `updated_at` 逆序时漏页/重复；050 催办增加同实例当前节点轮次 30 分钟冷却（命中返回 429 `10_050_REMIND_LIMIT`，响应含 `Retry-After` 头与 `details.retry_after_secs/retry_at`），无待办返回 409 `10_050_NO_PENDING`；`sequential` 会签节点派发时仅激活首位候选人并将有序候选人队列写入 `wf_step.required_branches`，前序同意（含加签完成后）才逐个激活下一位，队列耗尽才推进节点，严格串行。
- **迁移与回退**：本轮无 DDL 变更，未追加迁移、未修改已发布迁移语义（复用 `wf_node.name/field_modes`、`wf_step.required_branches` 等既有列）。隔离 PostgreSQL 18（`hope_mig_check`）演练：空库连续两次 `hope-migrate migrate` 幂等成功、`check-separation` 输出 `violations=0`；基线 219 表/19 个 B5 角色/1543 条规则/5 条 B5 迁移记录/`uq_wf_instance_04` 存在/`wf_instance` 3 个新增可空列；执行 `scripts/db/b5_s0_rollback.sql` 后 168 表/0 个 B5 角色/1004 条规则/0 条 B5 迁移记录/唯一索引删除/3 个新增列保留；再次 `hope-migrate migrate` 恢复 219/19/1543/5/索引存在/列保留。
- **测试与门禁**：`apps/api/tests/b5_s1_workflow_integration.rs` 由 4 项扩至 9 项（新增 5 项：模板/版本各接口 If-Match 412/428/422；任务/实例/委托/抄送 If-Match；044 详情可见性、`/records/*` 403/HIDDEN 与 052 游标；012 真实核实/证据校验/running 拒绝/013 unknown 落库与返回值/attempts；018 paused→disabled、节点 name/field_modes 持久化、零审批节点发布拒绝、串签严格串行与 050 冷却）。全量门禁（2026-12-27，隔离 PostgreSQL 18）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **121** 项（单元 49 + 集成 72，其中 B5 集成 9、b1 8、b2 19、b3 6、b3_project 9、b3_ticket 11、b4_s1 3、b4_s2 3、b4_s3 4）；`python3 scripts/ci/check_docs.py` 与 `docs/requirements/SHA256SUMS.txt` 校验通过。

### 21.9 05 独立验收阻断项整改（Q-01～Q-05，b5/backend）

- **Q-01（044 任务行级隔离）**：`crates/workflow/src/query.rs` 的 `get_record` 对 `wf_task` 不再走实例级申请人/办理人判断，改为任务行级：仅 `wf_task.assignee_id == principal.employee_id` 的本人办理人可见；具 041 宽权限（`wf_task` `read` 且 `all_authorized`，如流程主管/流程管理员）仍可读全量。同实例其他审批人读取非本人任务返回 404 `10_044_HIDDEN`（列表 `scope_clause` 不变）。
- **Q-02（020 原单失效守卫）**：`crates/workflow/src/service.rs` 的 `resume_instance` 在状态与 `If-Match` 校验后、任何写入前重验原单：`ct_version` 不存在或 `state IN ('void','replaced')`、`ct_change` 不存在或 `status='withdrawn'`、`svc_charge` 不存在或 `status='declined'`、其余已登记审批资源（合同/工单/财务/配置/知识/智能体/权限）原单不存在时，返回 409 `10_020_GUARD`，事务回滚、实例保持 `paused`、`wf_pause.ends_at` 保持为空且不写办理动作；未知资源不误拦。
- **Q-03（020 reason 必填与审计）**：`apps/api/src/handlers/workflow.rs` 的 `resume_instance` 改为读取原始 Body 并按正式契约 `API-10-020` 解析 `ReasonReq`（`reason` 必填 ≤500、`evidence_ids` 选填）：空 Body、非法 JSON、缺 `reason` 或空白 `reason` 均返回 422 `INVALID_FIELD`（字段定位在 `errors[0].field='reason'`，不是 `details.field`），并经 `record_rejection` 写入独立事务的 `sys_audit`（`result='deny'`、`action='wf_instance.sm1006-1-a05'`、`object_id=实例`、`changes.code='INVALID_FIELD'`）；服务层再次 `trim` + 长度 1～500 校验，成功时 `reason` 写入 `wf_action.opinion` 与成功审计 `changes.after.reason`。
- **Q-04（050 正式字段 reason）**：`RemindReq` 改为正式字段 `reason`（选填，去空白后 ≤300 字），保留 `message` 作为反序列化兼容别名（`#[serde(default, alias = "message")]`），文档与契约以 `reason` 为准；按 `API-10-050` 传 `{"reason":"..."}` 正常受理并写入 `wf_action.opinion` 与审计，超长返回 422 `INVALID_FIELD`。
- **Q-05（050 事件与通知）**：`remind` 按 PRODUCT §12.5.3 UI-10-05 与 G10 矩阵补齐：① 冷却改为按 `sys_event` `I2(object_type='wf_step', object_id=当前 pending 步骤, source_revision=round_no)` 查询 `event_code='wf.approval.remind'` 的 `MAX(occurred_at)`，距上次满 30 分钟允许（恰满 T0+30min 放行），冷却内 429 `10_050_REMIND_LIMIT` 并带 `Retry-After` 秒数与 `details.retry_after_secs/retry_at`；② 写 `sys_event`：`event_key='wf-remind:'+request_id`（U1 幂等去重）、`event_code='wf.approval.remind'`、`object_type='wf_step'`、`object_id=step_id`、`source_revision=round_no`、`occurred_at=recorded_at=ctx.now`、`request_id`、`snapshot={instance_id,pending_task_count}`；③ 站内通知落既有 `desk_todo`（不新增消息基础设施）：按当前 `pending` 任务 `assignee_id` 对应 `active` 账号去重，写入 `object_type='wf_instance'`、`object_id=实例`、`node_key='wf_remind:'+event_id`、`round_no=步骤轮次`、`urgency=2`、`status='open'`、标题含实例编号与催办原因（截断 ≤180 字），`ON CONFLICT DO NOTHING` 保证同一事件不重复通知；已办人不再收到通知；④ 响应 `data.id` 改为提醒事件 ID（`instance_id/reminded/row_version/accepted_at/retry_at/history_id/action_id` 保留，新增 `notified` 计数）；同一 `Idempotency-Key` 重放由 `start_write` 返回原结果，不重复写事件与通知。
- **测试与门禁**：`apps/api/tests/b5_s1_workflow_integration.rs` 由 9 项扩至 11 项：更新 044 用例断言同实例非本人任务 404 `10_044_HIDDEN`、流程主管宽权限 200；现有 020/050 用例改用带 `reason` 的正式 Body 与 `sys_event` 冷却回拨；新增 `b5_s1_fix2_api_10_020_resume_guard_and_reason_required`（void 原单 409 GUARD 且保持 paused/挂起时段未结束/无动作写入、拒绝审计；无 Body/缺 reason/空白 reason 422 + 每次拒绝审计；合法 reason 200 且 `wf_action.opinion` 落值）与 `b5_s1_fix2_api_10_050_remind_reason_event_notify`（`reason` 受理、`sys_event` 全字段与 `wf_step+round_no`、两位 pending 审批人各一条 `desk_todo`、幂等重放不重复、冷却 429 `Retry-After=1800` 不写事件通知、一人已办后冷却到期仅通知剩余 pending 处理人、恰满 30 分钟边界放行）。全量门禁（2026-12-27，隔离 PostgreSQL 18）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **123** 项（单元 49 + 集成 74，其中 B5 集成 11、b1 8、b2 19、b3 6、b3_project 9、b3_ticket 11、b4_s1 3、b4_s2 3、b4_s3 4）；`python3 scripts/ci/check_docs.py` 与 `docs/requirements/SHA256SUMS.txt` 校验通过。
- **迁移与回退**：本轮无 DDL 变更，未追加迁移、未修改已发布迁移（复用 `sys_event`/`desk_todo`/`wf_*` 既有表与列）。隔离 PostgreSQL 18（`hope_mig_check`）演练：空库连续两次 `hope-migrate migrate` 幂等成功；`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`；基线 219 表/19 个 B5 角色/1543 条规则/5 条 B5 迁移记录/`uq_wf_instance_04` 存在/`wf_instance` 4 个新增列；执行 `scripts/db/b5_s0_rollback.sql` 后 168 表/0 个 B5 角色/1004 条规则/0 条 B5 迁移记录/唯一索引删除/4 个新增列保留；再次 `hope-migrate migrate` 恢复 219/19/1543/5/索引存在/列保留，再跑分离校验仍 `violations=0`。未改动 B1～B4 任何行为与迁移。

### 21.10 B5-S2 模块 11 企业知识库后端实现与契约（分支 `b5/backend-s2`）

- **基线**：自 `b5/frontend` `935fec96db5c971b92ee1895525a35c5de47cf01` 新建 `b5/backend-s2`，不改写 B1～B4/B5-S1 已验收语义与已发布迁移。
- **迁移与回退**：只追加 `migrations/20261227000600_b5_s2_knowledge.sql`（`kb_revision.external/human_checked`、`kb_scope.version_label`、`kb_usage.customer_id` 外键、`kb_import_item.payload`、补齐 `kb_reviewer` 的 `api.11.072` 规则）与回退脚本 `scripts/db/b5_s2_rollback.sql`（删列/外键/规则并移除 `_sqlx_migrations` 中 20261227000600 记录，供回退后重放；删列会丢弃该增量列数据，回退前需评估备份）。未新增 `kb_embedding` 表，保持 15 张 `kb_*` 表。
- **API/状态机/权限**：实现 `API-11-001～073` 共 73 项（含 52 写/动作与 21 读/公开/门户/记录/收藏），10 组状态机 `SM1101/1103/1104/1105/1108/1109/1110/1112/1113/1116` 共 48 条边（`crates/knowledge/src/defs.rs`）；全部写操作走 `authorize_target(resource='kb')` → `If-Match` → `Idempotency-Key` 幂等凭据 → 短事务 + 审计（成功 `changes.after.reason`，422 字段错误在 `errors[0].field`）；Worker 接入 `apps/worker` 独立 tick，覆盖附件解析、导入项分类、发布到期与定期复核。
- **分级与隔离**：`internal/public/customer` 空间与 `public/scope/restricted/private/creator` 可见性按 `defs::is_visibility` 组合校验；员工读/搜要求空间启用、条目启用、修订已核准，`kb_access` 精确对象策略 deny 优先；公开/客户门户按发布目标（站点/客户）、时间窗、`cms_site` 状态、`iam_member`/`iam_member_site`、门户策略及客户合作生命周期实时复核；附件绑定基座 `B5-BLK-02` 未批保持禁用，清单与阅读返回 `binding_id: null` + `downloadable`（不伪造可用链路）。
- **撤权先于清索引**：停用空间/归档/回收/下架发布/复核下架均由先状态变更再 `kb_chunk.index_state='invalid'`（同事务），检索/阅读始终实时校验权限与发布状态；测试用 PostgreSQL 触发器断言「索引置 invalid 时不得仍处空间启用且存在有效发布」，并强制把分块改回 `ready` 后验证检索仍 0 召回。
- **TBD-101 双轨不双头**：空间 `review_template_id` 非空时 `API-11-028/029` 人工退回/核准被 409 `11_028/029_GUARD` 阻断，`API-11-008` 送审创建模块 10 实例并以 `wf_execution_command='knowledge.revision.approve'` 由流程终态驱动 `approved`、退回/驳回钩子驱动 `returned`（`crates/iam/src/binding.rs` 修正 `kb_revision` 绑定为 `sm1104-1-a01/a02`、核准消费 `sm1104-1-a04`）；无模板内部空间 `API-11-030` 仅允许 `internal` 空间且非 `external` 稿；公开/客户等对外修订不能经 030 免审。
- **范围与补字段**：`API-11-005` 支持 `kb_scope` 多行 OR/行内 AND（`product_id`、`edition_id`/`version_label`、`environment`、`module`、`min/max_release_id` 白名单忽略落 NULL）；上下文缺省 `environment/module` 视为通配；检索/记录按上下文过滤。P0 只读补字段：`S07` 已为 `API-11-019` 追加 `entry_id/space_kind/revision/code`（保留原字段）与 `API-11-018` 检索项 `entry_id/space_kind`；`S09` 已为 `API-11-068` 追加 `content/reply`（仅提交人、处理人、空间/条目负责人可见，其余 404 `11_068_HIDDEN`），列表不含正文。`S15` 正式目标是模块 12 的 `API-12-061`（S3 范围），`API-11-061` 为 `kb-access` 读接口无消息字段，本轮不伪造 `message_id/locator`，登记转 S3（详见下方 S15 顺延条）。
- **员工检索/收藏授权口径（结论：角色制，维持现状，不追加全员授权迁移）**：核查依据为 `docs/PRODUCT.md` §12.4.2「权限点、角色模板与『非管理员角色读取记录接口』对象级范围规则」（角色标签≠鉴权依据；角色标签作为建议岗位角色模板映射为「权限点集合 + 默认 `iam_rule` 数据范围」；运行时代码只判身份域 + `api.xx.yyy` 权限点 + `iam_rule` 范围；非管理员读取采用「角色模板授予必要读取权限点 + 服务端强制对象级行范围」）、§12.6.2 `UI-11-08` ①「入口、角色与权限点」（仅规定身份为登录员工 `Realm::Staff` 且当前有效任职，并列出所需权限点 `api.11.018/019/020/051/065/052/066/069/073`，未写「所有在职员工/全员默认授予」；对比 §12.5.2 `UI-10-04` 对 `api.10.052` 明确写「所有员工默认岗位可获授本人范围权限点」）、§12.8.1 与 TBD-96（角色模板→权限点集合+行范围策略码种子表，未授权默认拒绝）、§12.11.2 `B5M11-20/21/23`（员工检索/阅读/收藏按已授权空间及当前有效权限执行，未授权与撤权 0 召回）；`docs/traceability/需求追踪矩阵.md` §2.11 仅登记 `REQ-11-1.1/1.4` 的页面 `UI-11-08`、API 分组与表号，无全员授权口径；`docs/requirements/API接口详细设计-V1.0.md` `API-11-018` 权限「api.11.018 ／ 员工。员工会话及有效任职，按主体、部门、本人或协作范围」、`API-11-073`「api.11.073 ／ 当前员工」与《专项操作权限与状态机矩阵》G11/G33「员工，仅本人收藏」「当前员工」均为资格身份标签，须由角色模板授予权限点；`系统需求规格说明书 V1.0.md` §9.3/§9.4（角色按岗位授予、多角色叠加、未获授权默认拒绝）与 §11.1（内部知识库按任职、角色、部门、项目和个人授权访问）亦为角色授权制。故 `api.11.018` 仅授 `kb_admin`、`api.11.073` 授 `kb_admin`/`kb_maintainer` 保持 S0 角色种子现状，本轮不追加 `iam_rule`、不臆造「员工默认角色」；若后续产品明确全员可检索/可收藏，再按只追加迁移补授。
- **S15 顺延说明**：`docs/PRODUCT.md` §12.8.4 P0 补字段表 S15 的正式目标是模块 12 的 `API-12-061`（`ai-citation` 列表，Query 白名单非破坏补 `message_id:UUID`、`items[]` 建议补 `locator`/`source_available`），按模块归属与子切片属 B5-S3 范围；任务描述中的 `API-11-061` 是模块 11 `kb-access` 详情接口（无消息/引用字段），与正式文档冲突，以正式 PRODUCT §12.8.4 为准。本轮 S2 不在 `API-11-061` 伪造 `message_id/locator`，S15 整体顺延 S3 实施并纳入模块 12 验收。
- **路由缺陷修复与全量扫描（B5-S2 前端联调返修）**：`GET /api/v1/staff/records/kb-space/{id}` 原先误绑双 `Path` 参数处理器 `records::get_record`，axum 直接返回纯文本 500；已改为单 Path 处理器 `knowledge::read_space`（委托 `query::get_record` 并包 `ApiOk` JSON 信封）。同时修正 `query::get_record` 隐藏错误码由详情权限点编号生成（如 `kb-space` 为 `11_055_HIDDEN`，符合 `API-11-055` 业务错误），不再误用列表前缀 `11_041_HIDDEN`。已用脚本全量解析 `apps/api/src/routes.rs` 全部 `.route(...)` 的路径参数个数并与处理器 `Path<...>` 元数比对，覆盖模块 10（工作流模板/版本、审批任务、动作路由）与模块 11（`records/*`、动作路由及宏生成动作处理器）；除该处外未发现其他单参数 `{id}` 误绑多参数处理器。新增集成测试 `kb_s2_space_record_route_055_json_envelope_and_021_patch` 断言 `API-11-055` 直连 200 JSON 含 `visibility/review_days/remind_days/row_version`、无权限 403 JSON 信封、不存在 404 JSON `11_055_HIDDEN`（均非 500 纯文本），以及同路径 `API-11-021` PATCH 改名回归不破。
- **`API-15-010` 客户受控附件下载（结论：不属本轮，顺延）**：`GET /api/v1/portal/files/{id}/content?binding_id=...` 属模块 15 跨模块文件接口而非模块 11 的 73 项正式 API；`docs/PRODUCT.md` §12.6.2 `UI-11-07`「客户帮助中心」⑥ 暂停边界明确“附件下载与关联附件列表在 `API-15-010/028` 路由及 `TBD-100` 附件绑定基座获批落地前暂停开放（按钮禁用，绝不用模拟文件验收）”，且 §12.6.2 `UI-11-07` 页面规则要求 `binding_id` 缺失/为空时禁用按钮、绝不随机生成 UUID；§12.8.3 跨模块引用接口表要求 `binding_id` 必填并校验 `sys_attachment` 绑定与当前企业成员/原单权益；§12.8.3 `TBD-100` 与 §12.9.2 `TBD-100` 冻结卡明确跨批拉入 `sys_attachment` 与安全核验 Worker 需负责人批准，批准前生产开放附件绑定受限，且 `docs/PROGRESS.md` B5 第 58 行 `B5-BLK-02` 仍为“阻断（附件上传/绑定/下载子功能未批暂停：前端禁用附件入口、后端拒绝非 ready 文件；文字检索/审核主链可在获批范围推进）”，未见 `TBD-100`/`API-15-010` 获批记录。故本轮不补伪造下载链路，`API-15-010` 保持未注册（404），与前端因 `binding_id:null` 禁用按钮一致，顺延至 `B5-BLK-02`/`TBD-100` 获批且模块 15 跨模块实现落地时补真实实现（连通 `sys_attachment` 绑定、`sys_file.status='ready'`、客户当前企业/原单逐对象鉴权与下载审计）。另核对 `docs/contracts/跨模块衔接规则-契约测试清单.md`：`CT-15` 与 `CT-B04` 分别为平台许可受限公开内容与受限期间计时规则，不涉及附件下载路由；本结论以 PRODUCT §12.6.2/§12.8.3/§12.9.2 与 `B5-BLK-02` 为准。
- **范围外（不做）**：不建 `kb_embedding`/pgvector，`API-11-039` 返回 422 `11_039_STATE`（语义索引未启用），`API-11-071` 对不存在模型 404 `11_071_MODEL_HIDDEN`、存在模型返回空候选集；`UI-11-09` 保持条件隐藏。
- **测试与门禁（2026-12-27，隔离 PostgreSQL 18）**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **134** 项（其中 S2 新增 11 项：`hope-knowledge` 单元 4 + `b5_s2_knowledge_integration` 集成 7，覆盖 TBD-100/101、撤权先于清索引触发器与强制 ready 0 召回、公开/门户跨客户隔离、范围条件、导入/工单/复核 Worker、反馈 S09、收藏与净化、`API-11-055` 单参数路由 JSON 信封与 `021` PATCH 回归）；隔离库 `hope_b5s2_verify_fix` 连续两次 `hope-migrate migrate` 幂等、`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`，`hope_runtime` 实测 `CREATE TABLE` 与读 `_sqlx_migrations` 均 permission denied；执行 `b5_s2_rollback.sql` 后增量列移除且 072 规则 4→3，重放迁移恢复 2 列与 4 条规则；`python3 scripts/ci/check_docs.py` 与 `docs/requirements/SHA256SUMS.txt` 通过。**以上为 03 自测，待 05 独立验收；未合并 `main`、未打 tag、未部署。**
- **05 独立验收 S2 不通过整改（基线 `413cbd18`，2026-12-27）**：
  - **对象级行范围（高危，TBD-96 / PRODUCT §12.4.2 模块 11 行）**：`crates/knowledge/src/access.rs` 新增多动作策略判定 `policy_decision_actions` 与空间级 `space_policy_decision`（显式 deny 优先于角色权限点，允许 `read/search/admin/write/review/publish` 分动作判定）；`crates/knowledge/src/query.rs` 为 14 类记录资源的列表（`041～054`）与详情（`055～068`）统一叠加对象级范围：`space_visible_with`（私有/受限/范围空间仅负责人、对象归属关系、显式策略授权或默认内部可见性范围内可见）、`space_managed_with`（空间管理=负责人或显式 `admin/write`，deny 优先）、`revision_record_readable`（他人私有/受限修订不可读；显式策略 deny 优先；已核准修订回落到 `staff_revision_readable`；草稿/审核中仅作者/编辑/条目或空间负责人/策略授权/复核指派可见）、`review_visible_by_id`（`049/063` 非管理员强制 `owner_id=principal.employee_id`，空间负责人或受管空间策略 `admin/write/review` 可读所管空间全部）、`usage_visible_fields`（`053/067` 仅本人 `account_id` 或所管空间）、`feedback_visible_with`（`054/068` 仅提交人/处理人/所管空间，列表不含正文）、`import_visible_by_id`、`favorite_visible_with`（`052/066` 仅本人或所管空间）、`link_target_fields`；`service.rs` 的 `API-11-021` PATCH、`022/023` 空间动作、`002/003` 目录与策略创建增加空间负责人/策略 `admin/write` 校验（非管理范围 `021/022/023` 返回 404 `11_0xx_HIDDEN`，`002/003` 返回 403 `FORBIDDEN`）。覆盖 05 复现的 GATE-08 8 条断言：`kb_editor` PATCH 他人空间被拒、读他人私有空间 `055` 与私有修订 `058` 隐藏 `11_055/058_HIDDEN`、`041` 列表排除私有空间；显式 deny 空间的 `kb_admin` 角色用户读 `055/058` 仍隐藏且 `041` 排除；`kb_reviewer` `049` 仅本人 `owner_id`；`kb_maintainer` `053` 仅本人记录；`kb_editor` `054` 他人空间反馈返回 0 条。
  - **互链标题泄露（高危）**：`051/065` 的 `kb-link` 列表与详情按源修订可读过滤；目标条目以 `staff_entry_visible` 实时判定（空间启用、条目启用、修订已核准、策略 deny 优先、可见性默认），无权或目标下架时 `target_title=null`、`target_available=false`，不返回标题/正文片段；源修订不可读返回 `11_065_HIDDEN`。
  - **`API-11-011` 办结校验**：`crates/knowledge/src/service.rs` 的 `resolve_feedback` 对 `revision_id` 由“仅校验存在”改为必须 `state='approved'`；草稿/审核中/已退回等状态返回 422 `11_011_REVISION_NOT_APPROVED`（消息含当前状态），不存在返回 422 `11_011_REVISION_INVALID`；拒绝时不落 reply、状态保持 `processing`，已核准修订可正常 closed 并回写 `resolved_revision_id`。
  - **观察项处置**：① 附件解析完成即置分块 `ready` → **修正**：`worker::parse_attachments` 解析后分块保持 `pending`，仅 `API-11-031` 核实通过（`parse_state='verified'`，即 SM1112-1 A01“来源有效且分词成功”）同事务将本附件 `pending` 分块置 `ready`；检索仍实时校验附件 verified + `sys_file.status='ready'` + 发布有效，现有测试更新为先断言 pending、031 后再断言 ready。② `API-11-070` 公开下载 `Content-Length` 取 `sys_file.byte_size` 与 blob 实际长度不一致会 panic → **修正**：`load_public_attachment.byte_size` 与 handler 响应头均取实际 blob 长度；测试把 `sys_file.byte_size` 改为 `999999` 后下载仍 200、正文完整且 `Content-Length` 等于实际字节数。③ `API-11-036` 复核下架 `result` 落 `reason` → **登记保留（不修代码）**：核对 `API-11-036` 请求契约仅 `reason`（必填≤500）与 `evidence_ids`，无 `conclusion` 字段；《数据库详细设计》`kb_review.result` 为“复核意见”自由文本，写入 `reason` 即复核意见，不违背契约；集成测试新增断言 `result='复核下架'`。④ 模块 10 `wf_node.assignee_spec` 为 NULL 时 `submit` 500 → **修正**：`crates/workflow/src/service.rs` 节点读取全部改 `Option<Value>` 并以 `{}` 兜底（提交调度、节点/候选、预览、抄送），新建版本时省略或 `null` 的 `assignees` 落库 `{}` 强制非空；不改 B5-S1 已验收语义。新增 `it_10_02_null_assignee_spec_submit_fallback_and_create_default` 验证新建省略字段落库非空、历史 NULL 节点提交返回 200 并挂起（paused）不 500。
  - **验证与门禁（2026-12-27，隔离 PostgreSQL 18）**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **136** 项（新增/更新：`b5_s2_knowledge_integration` 8 项含新增 `kb_s2_remediation_row_scope_links_011_and_observations` 覆盖 GATE-08 8 条、互链脱敏/下架、011 草稿拒绝、附件 pending→verify→ready、070 长度不一致、036 result；`b5_s1_workflow_integration` 12 项含新增 NULL `assignee_spec` 回归）；03 在 `/tmp` 探针副本上以最终构建重跑 05 探针 `probe.py` **400/400** 通过（含 GATE-08 8 项、链接 051/065、011、061/066 等全量扫尾）与 `probe_supp.py` **11/11** 通过。隔离库 `hope_b5s2_qa_fix`：连续两次 `hope-migrate migrate` 幂等（`_sqlx_migrations=27`、`kb_*` 15 张、无 `kb_embedding`），`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`；runtime `CREATE TABLE` `permission denied for schema public`（本次按集成测试同一默认授权顺序，runtime 可读 `_sqlx_migrations` 元数据 27 行，不影响无 DDL 的分离结论）；执行 `scripts/db/b5_s2_rollback.sql` 后 `_sqlx_migrations` 27→26、`kb_revision.external/human_checked` 与 `kb_scope.version_label`/`kb_usage.customer_id`/`kb_import_item.payload` 5 列均移除、`api.11.072` 规则全角色 4→3（`kb_reviewer` 1→0），重放 `hope-migrate migrate` 恢复 27 条迁移记录、5 列与 4 条规则；`python3 scripts/ci/check_docs.py` 与 `docs/requirements/SHA256SUMS.txt` 通过。**以上为 03 整改自测，待 05 复验；未推送远端、未合并 `main`、未打 tag、未部署。**

### 21.11 B5-S3 模块 12 AI Agent 智能体后端实现与契约（分支 `b5/backend-s3`）

- **基线与范围**：自远端 `b5/frontend-s2` `778d1a0` 新建 `b5/backend-s3`，只在本分支写入；不改写 B1～B5-S2 已验收语义与已发布迁移。实现 `docs/PRODUCT.md` §12 模块 12 全部 **93 项** API：`API-12-001～087` 87 项正式 + 已获批补口 `API-12-088～093` 6 项（088 连接下拉、089 外传撤销、090 渠道关闭、091 待接队列、092/093 本人操作单列表/详情）。S0 已建 **19 张 `ai_*` 表**与 `api.12.*` 93 个权限点全部沿用，本轮不新增表；新增 crate `hope-ai`（`crates/ai`）与处理器 `apps/api/src/handlers/ai.rs`。
- **状态机 14 组 58 边**：`SM1201-1` 智能体启停、`SM1202-1` 模型启停、`SM1203-1` 版本试运行/送审/退回/发布/停用（含送审 `instructions_hash` 与可选审批）、`SM1204-1` 渠道开放/关闭、`SM1206-1` 外传许可有效期派生（planned/active/expired/revoked，含 089 `A03/A04` 撤销）、`SM1207-1` 工具启停（停用时关联操作单失效）、`SM1209-1` 会话 bot/human/closed、`SM1210-1` 消息 generating/done/failed/purged、`SM1212-1` 调用 running/unknown/done/failed、`SM1214-1` 操作单 14 边（预览/确认/送审/执行/部分完成/成功/失败/失效/未知）、`SM1215-1` 操作明细 pending/unknown/success/failed、`SM1217-1` 额度预占 reserved/unknown/settled/released、`SM1218-1` 接管进度派生（waiting/active/ended）、`SM1219-1` 评价处理（含 049 质检办结）；58 边定义与硬禁/权限映射在 `crates/ai/src/defs.rs`，单元测试断言 14 组 58 边计数与硬禁分类。
- **迁移与回退（只追加）**：新增 `migrations/20261227000700_b5_s3_ai.sql`：`ai_agent.name` 放宽 `varchar(120)`、`ai_egress.purpose` 放宽 `varchar(100)`；`ai_operation` 增 `initiated_by`/`preview_hash` 与 `ix_ai_operation_07`；`ai_version` 增 `instructions_hash`/`gate_result`/`submitted_at`；`uq_ai_channel_04` 覆盖 `COALESCE(site_id::text,'__staff__')` 且 `WHERE enabled` 保证同站点同渠道仅一个生效入口；新增 `ix_ai_egress_04/ix_ai_handoff_04/ix_ai_message_04/ix_ai_call_05/ix_ai_citation_04`。回退脚本 `scripts/db/b5_s3_rollback.sql`：删除上述新增索引/列并删除 `_sqlx_migrations` 中 `20261227000700` 记录供回退后重放，不触碰 S0 表/数据与 B1～B5-S2；varchar 放宽不回缩；删列会丢弃 S3 增量列数据，回退前需评估备份。隔离 PostgreSQL 18（`hope_s3_rb`）实测：空库连续两次 `hope-migrate migrate` 幂等（28 条迁移记录、19 张 `ai_*` 表、5 个新增列、7 个新增索引）→ 执行回退后 19 张 `ai_*` 表保留、27 条迁移记录、新增列/索引 0 → `hope_runtime` `CREATE TABLE` 返回 `permission denied for schema public` → 再次 `hope-migrate migrate` 两次恢复 28 条记录/5 列/7 索引 → `check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`。
- **硬约束落地**：
  - **工具调用硬禁与确认**（TBD-105）：`defs.rs` 硬禁清单覆盖审批/授权/转账/中奖调整/改价/退款/付款/发放/提成/关单/删凭据等高危动作，且仅允许注册方法白名单（`crm.contact.note.update`、`crm.opportunity.note.update`、`crm.intent.note.update`、`ticket.note.update` 等受控备注类）；`API-12-033` 命中硬禁返回 422 `12_033_CONSTRAINT`，未注册方法 422 `12_033_REFERENCE`；`API-12-007` 预览只读取原单并固化 `preview_hash`，零写入；`API-12-008` 在 `confirmed=false` 时返回 409 `12_008_CONFIRM_REQUIRED`，原单与操作单均零改动、状态保持 `confirming`；`confirm` 模式仅在白名单列上按 `expected_version` 条件更新；`approve` 模式只升 `reviewing` 并送模块 10 审批，不直接写原单；批准后由 `crates/workflow/src/service.rs` 的 `ai.operation.execute` 执行器重验审批归属、操作单 `row_version`/源版本、`preview_hash`（审批快照与重算预览摘要双重比对）、工具启用与发起账号有效、全部明细 `expected_version` 后执行，篡改预览返回失败且原单零改动（防「批 100 执 99999」）。
  - **额度并发**：`crates/ai/src/chat.rs` 对命中的 `ai_quota` 按 id 升序 `FOR UPDATE` 行锁，先校验 `used + reserved + 1 > cap` 即拒绝 409 `BUDGET_EXHAUSTED`，再原子累加 `reserved` 并写 `ai_quota_hold`，结算/释放同事务更新 `used/reserved`；金额/额度全部 `BigDecimal` + `NUMERIC` + 十进制字符串，禁用浮点。集成测试 20 个独立会话并发（cap=10）实测 10 成功、10 拒绝、`used=10`、`reserved=0`、`settled` hold=10，未超发。
  - **撤权与引用即时失效**：发送消息、读取增量、会话详情、SSE 每次重验服务端当前有效身份与权限（`access::staff_active`：账号启用 + 员工在职/休假 + 有效角色绑定或岗位角色；客户成员状态/站点授权/合作生命周期；公开访客站点与 `visitor_key` 归属），撤权后发送/读取/记录接口 403 且模型调用计数不增；`context` 会话原单不存在或版本变化返回 `SOURCE_CHANGED`。引用 `source_available` 实时按 `kb_revision.state='approved'`、`kb_space.active`、`kb_publication.state='active'`（未撤销、发布时间窗内）计算，失效时 `label='引用已失效'`、`locator=null`；会话知识检索按当前受众收敛（员工仅启用空间已核准修订；公开仅本站 `state='active'` 对外发布且 `space.kind='public'`；客户仅本企业/本站发布或本站公开），不命中未公开知识或他方内容。
  - **CT-14 本地故障零外泄**：`crates/ai/src/provider.rs` 为可配置 provider 接口（默认本地桩；`HOPE_AI_PROVIDER=real|external` 时 fail-closed 返回 503 `12_024_PROVIDER_BLOCKED`，如实标注真实供应方与密钥注入规范未提供）；主模型本地故障且备用外部模型无有效 `ai_egress` 许可时返回 `route=degrade`，保留原文检索/人工办理提示，外部桩请求计数严格为 0；`API-12-003` 拒绝本地主模型绑外部备用（422 `12_003_MODEL_BOUNDARY`）；外部调用前经 `mask_sensitive` 脱敏手机号、邮箱、银行卡/长数字（内外审核分离，本地与外部请求分离计数）。
  - **CT-13/CT-15 边界与脱敏**：公开/门户/员工会话三域隔离，站点/企业/成员/访客逐对象校验；会话详情不返回 `instructions`、模型连接与 `credential_ref`（记录查询统一移除 `credential_ref`）；消息正文按角色与当前授权裁剪（`purged` 返回 `null`，非本人接管/质检/管理员掩码）；对外错误与审计不输出密钥/堆栈/SQL。
  - **P0 只读补字段（非破坏）**：S15 `API-12-061`（及 079）补 `message_id`（由 `ai_call.output_id` 关联）与 `items[]`/记录的 `locator`、`source_available`；S13 `API-12-070` 版本详情含 `instructions/policy/tools`（及 `knowledge`）；S14 `API-12-059` 列表与 077 详情强制 `seq/role/body`；均保留原字段，不改变既有字段语义。
  - **Worker 与生命周期**：`apps/worker` 接入 `hope_ai::worker::run_once`，按 `purge_at` 到期清理消息正文（`body=NULL`、`state='purged'`、写 `redact_at`）并追加审计；不依赖通知/事件回滚业务事实。
  - **联调修正（2026-12-28，04 前端反馈）**：
    - `API-12-087` 读权判定由错误的 `iam_rule.resource='crm'` 前缀改为与模块 02/03/04/05 规则种子对齐的实际表名（`crm_customer`、`crm_opportunity`、`crm_lead`、`ct_contract`、`svc_ticket` 等及 `'*'`），动作命中 `read`/`list`/`*`；并叠加逐对象 `hope_iam::load_target + authorize` 校验数据范围/站点主体隔离，显式 `hidden`/`deny` 字段返回 `403 12_087_FIELD_DENIED`，`masked` 字段只写入掩码值。新增集成测试 `ai_context_conversation_crm_read_permission`：持有 `api.12.087` 且具 CRM 读权（`ai_admin + sales`）的员工对本人客户调用 `087` 返回 **200**（`data.id`/`field_keys`/`row_version=1`）；仅 `ai_admin` 无 `crm_*` 读规则调用返回 **403 `12_087_FIELD_DENIED`**。
    - 额度耗尽 `409 12_014/019/024_BUDGET_EXHAUSTED` 状态码与错误码保持不变；`message` 附带 `used/reserved/cap/unit` 数值，`details.quota` 为 `{used, cap, reserved, unit}`（前 3 项十进制字符串，`unit` 为原额度单位，供无 `064` 权限的公开/客户会话展示）。额度并发测试补充断言 `details.quota.cap=10`、`unit=count`、`used/reserved` 字符串及 `message` 含四字段。
- **05 独立验收 B5-S3 12 项阻断整改（2026-12-28，被测 `7b70bcf`）**：
  - **P0-1 `007/008` 逐对象鉴权与 `call_id` 归属**：`preview_operation` 校验 `ai_call` 归属（输入消息所属 `ai_conversation.account_id == 当前账号` 且渠道为 `staff`，否则 404 `12_007_CALL_SCOPE`）、工具权限点（422 `12_007_TOOL_FORBIDDEN`）；对每个目标原单调用 `hope_iam::load_target + authorize`（`update` 与 `read` 双重校验），无规则/越出数据范围/隔离不符/字段 `hidden|deny` 一律 422 `12_007_TOOL_FORBIDDEN` 且不泄露 `before` 明文，`masked` 字段预览 `before/after/changes` 全部写 `***`。`008` 在锁行复核阶段重跑 `load_target + authorize`（含字段模式），预览后权限收紧为 `hidden/deny` 或 `masked` 但快照非掩码值均 422 `12_008_PREVIEW_CHANGED`、原单零改动且操作单置 `invalid`、未执行明细清 `failed`；`masked` 执行仅写 `***`。
  - **P0-2 明细状态闭集**：`ai_operation_item.state` 仅允许 `pending/success/failed/unknown`，`chat::apply_items`（008 免审执行）与 `workflow::service` `ai.operation.execute`（审批执行器）成功均写 `success`（清除 `done` 越界值）；重试筛选仅接受 `failed` 明细。
  - **P0-3 `API-12-009` 重试语义**：选中任何 `success`/`unknown`/`pending` 项或混合勾选 `failed+success`/`failed+unknown`、空数组、重复/非本单明细整体返回 422 `12_009_ITEM_UNCERTAIN`，不静默部分重试、不新建操作单；仅 `partial`/`failed` 汇总可重试；重试按失败项当前版本与当前值生成**新 `ai_operation`（新 `request_key`、`confirming`、明细 `pending`）与新 `preview`**（记录 `prior_operation_id`/`prior_item_ids`），原操作单及原明细状态/版本/预览不变（含汇总 `failed` 的失败项可重试）。
  - **P0-4 接管链路**：`017/022` 仅创建 `ai_handoff`（`waiting`，返回 `state=waiting`、`fallback=leave_message`），**不置会话 `human`、不修改会话 `row_version`**，待 `010` 受理后由 `SM1209-1-A01` 进入 `human`；`reason` 超 300 字符 422；待受理接管期间发送消息走留言回退（仅落用户消息、不调用模型、不预占额度、不新增 `ai_call`/助手消息）；`010` 成功响应补 `conversation_id`；`048` 交回机器人前校验渠道 `enabled` 且在投放时段（`starts_at<=now<ends_at`）、版本已发布、智能体启用，任一失效返回 409 `12_048_GUARD` 且不翻转会话/接管状态。
  - **P0-5 会话流与鉴权**：关闭会话发送返回 409 `12_024/014/019_CHAT_ENDED`；关闭会话 SSE 返回 409 `12_029/027/028_STREAM`；`after` 非整数或负数返回 400（`12_0xx_CURSOR`/`12_0xx_STREAM`），不再静默按 0；公开 `030` 无 Cookie/Key 或他人 Cookie 返回 401 `12_030_SESSION`；门户 `031` 跨客户返回 401 `12_031_SESSION`。
  - **P0-6 `012` 工单与评价校验**：`012` 成功响应补 `ticket_no`（`AI-T` + UUIDv7，与 `svc_ticket.ticket_no` 一致）；`title` >160 或 `summary` >2000 返回 422 `12_012_TICKET_CONFIRM`；`016/021/026` 对不存在、非本人/跨站/跨会话、非智能体或坐席回答、已清理回答统一返回 422 `12_016/021/026_ANSWER_INVALID`，不泄露他方消息存在性。
  - **P0-7 真实供应方全局 fail-closed**：`HOPE_AI_PROVIDER=real|external` 时 `provider::generate` 入口与 `chat::send_message` 模型调用前全局阻断，本地主模型同样返回 503 `12_024_PROVIDER_BLOCKED`，不新增 `ai_call`、消息、额度占用或会话版本变化（`human`/待受理留言回退不受影响）。
  - **P1-8 缓存头（05 复验收口）**：路由层统一装饰——`apps/api/src/middleware.rs` 的 `request_context` 在响应返回前对 `is_private_no_store_path(path)` 命中的私密请求统一写 `Cache-Control: no-store` 与 `Pragma: no-cache`，命中前缀：`/api/v1/portal/`、`/api/v1/public/knowledge/`、`/api/v1/public/ai/`、`/api/v1/staff/ai/`、`/api/v1/staff/me/ai/`、`/api/v1/staff/records/ai-`、`/api/v1/staff/actions/ai-`、`/api/v1/staff/definitions/ai-`；统一覆盖 2xx 与 4xx（含未认证 401、CSRF 早退、路由 404/405）。已移除 `handlers/ai.rs` 中公开 `030`、客户 `031`、员工 `032` 的逐处理器 `with_no_store` 手加，全部走同一响应头装饰。
  - **Cache-Control 覆盖清单实测**（`b5_s3_ai_integration::ai_handoff_session_stream_portal_ticket_and_cache_control`）：公开 `/api/v1/public/ai/conversations`（013 创建）、`/{id}`（030 200/401 无 Cookie/401 他人 Cookie）、`/{id}/messages`（015 200/400；014 200/留言回退/409 关闭）、`/{id}/stream`（027 200/400/409）、`/api/v1/public/ai/feedback`（016 422 无效/跨访客）、`/{id}/handoff`（017 422/200）；门户 `/api/v1/portal/ai/conversations`（018）、`/{id}`（031 200/401）、`/{id}/messages`（019 200/409；020 200/400）、`/{id}/stream`（028 200/400/409）、`/api/v1/portal/ai/feedback`（021 422 无效/跨客户）、`/{id}/ticket`（012 200/422×2）；员工 `/api/v1/staff/ai/conversations`（023）、`/{id}/messages`（024 200/409；025 200/400）、`/{id}/stream`（029 200/400/409）、`/{id}`（032）、`/api/v1/staff/ai/feedback`（026 422）、`/api/v1/staff/ai/handoffs/{id}/accept`（010）、`/api/v1/staff/actions/ai-conversation/{id}/{action}`（048 409）、`/api/v1/staff/ai/connections`、`/api/v1/staff/ai/handoff-queue`、`/api/v1/staff/me/ai/operations`，以及 `/api/v1/staff/records/ai-message|ai-citation|ai-feedback|ai-operation|ai-agent` 列表与 `/api/v1/staff/records/ai-agent/{id}` 详情，均实测 `Cache-Control: no-store`（含 4xx）。
  - **P1-9 `087` 上下文事件与重验**：新建上下文会话写 `sys_event`（`event_code=ai.context.created`，对象类型 `ai_conversation`）；`subject.snapshot` 仅存 `resource/object_id/source_version/field_keys` 引用，不落字段明文；`024` 发送与 `025/029/032` 读取/详情/SSE 每轮重验 `has_resource_read + load_target + authorize(read)`、字段 `hidden/deny` 拒绝与 `row_version` 一致，调岗/原单转交或撤权后返回 403 `12_024_FIELD_DENIED` / 401 `12_032_SESSION`（增量读取 422 `12_025_CHAT_SCOPE`），模型调用与 `ai_call` 不增加。
  - **P1-10 `070` 空条件**：`ai_knowledge.conditions IS NULL` 时 `070` 版本详情按 `{}` 返回，不 500。
  - **P1-11 状态机与撤销动作码**：`SM1214` A05 修正为 `preview->invalid`（58 边总数不变，补单元断言）；`ai-egress` 撤销 URL 接受 `sm1206-1-a03/a04`，服务端按 `starts_at` 判定阶段（未生效 a03、已生效 a04），阶段不符 422 `12_089_STATE`，成功返回 `action_code` 与 URL 一致（active 许可 `sm1206-1-a04` 200、`action_code=sm1206-1-a04`）。
  - **P1-12 篡改预览执行失败终态**：审批执行器对 `preview_hash`/摘要不一致、工具/账号失效、预检失败分支均将 `ai_operation` 置 `invalid`、`pending/unknown` 明细清为 `failed` 并写审计，不再停留 `reviewing/pending`；`008` 确认失败路径同样清终态。
  - **新增集成覆盖**：`b5_s3_ai_integration` 扩至 8 项（新增 `ai_operation_object_auth_and_retry_semantics`、`ai_handoff_session_stream_portal_ticket_and_cache_control`、`ai_provider_fail_closed_and_egress_a04`，并扩展原工具/087/引用失效用例）；`hope-ai` 单元补 `sm1214_a05_is_preview_to_invalid`。
- **测试与门禁（2026-12-28，隔离 PostgreSQL 18，本地）**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 通过；`cargo test --workspace` 全绿 **148** 项（单元 57 + 集成 91；其中 B5-S3：`hope-ai` 单元 4 项 + `b5_s3_ai_integration` 集成 8 项，覆盖工具硬禁/`confirmed=false` 零改动/approve 经模块 10 模板审批执行与预览篡改 `PREVIEW_CHANGED` 拒绝（操作单 `invalid`、明细清 `failed`）、明细闭集 `success`、007/008 逐对象鉴权与 `call_id` 归属/`hidden`/`masked`、009 成功项与混合勾选拒绝及 partial/failed 新建操作单与 preview、本地故障 CT-14 外部桩 0 请求、`HOPE_AI_PROVIDER=real|external` 全局 503 `12_024_PROVIDER_BLOCKED` 且 `ai_call` 不增、额度并发 10/10 不超发与 409 数值、撤权与引用失效及 P0 059/061/070/077 补字段（含 070 `conditions IS NULL`→`{}`）、087 CRM 读权 200/403 与 `sys_event`/无明文快照/调岗撤权重验、017/010/048 接管链路与待受理留言回退、关闭会话发送/SSE 409 与 `after` 非数值 4xx、030/031/032 会话 401、公开/门户/员工全量私密 AI 会话与记录接口 2xx/4xx `Cache-Control: no-store`（路由级统一装饰，含 010/048/records 与错误响应）、012 工单 `ticket_no`/长度 422、016/021/026 无效或跨会话评价 422 `ANSWER_INVALID`、`SM1214 A05 preview->invalid` 与 `ai-egress sm1206-1-a04` 撤销动作码一致）；隔离 PostgreSQL 18 新库 `hope_mig_check` 再次实测 `hope-migrate migrate` 两次幂等（28 条迁移记录、19 张 `ai_*` 表、5 个 S3 新增列）、`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`、执行 `scripts/db/b5_s3_rollback.sql` 后重新 `hope-migrate migrate` 恢复 28 条记录/19 表/5 列/7 索引，`hope_runtime` 执行 `CREATE TABLE` 返回 `对模式 public 的权限不足`；`python3 scripts/ci/check_docs.py` 与 `docs/requirements/SHA256SUMS.txt` 校验通过。**以上为 03 自测，待 05 独立验收；未合并 `main`、未打 tag、未部署。**
- **阻断与未闭环项（如实标注，不伪造成功）**：
  - 生产 `credential_ref` 密钥注入规范与获准模型供应方清单未提供（`B5-BLK-05`）：**真实商业模型外发与计费实测阻断**；本轮仅以可配置 provider 接口 + 本地桩验证链路与零外泄边界，真实外发路径在 `HOPE_AI_PROVIDER=real|external` 下 fail-closed 返回 503 `12_024_PROVIDER_BLOCKED`；模型调用 `estimated_fee/actual_fee` 在桩模式记为 0，未做真实计费断言。
  - AI 评测样本集缺失（`B5-BLK-03`）：`API-12-042` 发布仅执行模型配置/工具绑定完整性与审批校验，**量化质量达标判定暂停**，只做硬安全用例；不宣称 `Hit@5`/误答率等质量指标达标。
  - `approve` 模式依赖环境已配置并发布 `ai_operation`/`sm1214-1-a01` 审批模板；未配置模板时 `API-12-008` 保留 `reviewing` 与占位 `wf_instance`（无待办、不执行任何写入），须先由模块 10 发布模板后再审批；集成测试已自建并发布模板验证完整批准执行与篡改拒绝链路。
  - 公开/门户/员工三域会话主链路（`013/014/015/017/018/019/020/021/022/024/025/027/028/029/030/031/032`、`012/016/026/048`）、`087` 上下文（含 `sys_event`、无字段明文快照、调岗/撤权后旧会话重验）与 `009` 重试语义已补集成用例；其余管理类只读查询（`059/061/070/077` 等）与部分 Worker 到期清理路径仍以单元/既有用例覆盖，未逐接口单列集成用例；真实对象存储/OSS 附件与 SSE 长连接逐帧增量推送未在本轮做外部实测（SSE 以 `after` 游标按消息快照输出 `event_id/message_id/kind/text` 帧与 `done` 终帧）。
