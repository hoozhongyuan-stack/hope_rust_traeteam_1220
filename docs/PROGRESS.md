# 进度台账

> 更新时间：2026-12-25 00:56（北京时间）
> 台账规则：状态仅允许「未开始 / 进行中 / 待验收 / 已验收 / 阻断」。B0 已验收，B1 起未开始，不得预填完成。证据须可核验；实现与验收、模拟与实测分开标注。每次更新须同步修改本表与文首北京时间。

## 进度表

| 批次 | 任务 | 负责人 | 状态 | 证据 | 北京时间更新时间 |
|---|---|---|---|---|---|
| B0 | 归档 13 份 V1.0 需求文档至 `docs/requirements/`（原样复制，附校验和） | 03 Rust 架构与数据库 | 已验收 | [docs/requirements/](requirements/) 13 份 + [SHA256SUMS.txt](requirements/SHA256SUMS.txt)（`sha256sum -c` 全部 OK）；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B0 | 编写项目总览、范围边界、文档索引、决策入口与 B0–B6 批次计划 | 03 Rust 架构与数据库 | 已验收 | [docs/PROJECT.md](PROJECT.md)；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B0 | 建立进度台账 | 03 Rust 架构与数据库 | 已验收 | [docs/PROGRESS.md](PROGRESS.md)；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B0 | 建立 16 模块需求追踪矩阵骨架 | 03 Rust 架构与数据库 | 已验收 | [docs/traceability/需求追踪矩阵.md](traceability/需求追踪矩阵.md)；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B0 | 编写跨模块衔接规则契约测试清单（16 组 + 4 项边界规则） | 03 Rust 架构与数据库 | 已验收 | [docs/contracts/跨模块衔接规则-契约测试清单.md](contracts/跨模块衔接规则-契约测试清单.md)；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B0 | 编写工程硬规则 `AGENTS.md` | 03 Rust 架构与数据库 | 已验收 | [AGENTS.md](../AGENTS.md)；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B0 | 建立 CI 骨架（文档检查常开，Rust / Node 任务按目录存在启用） | 03 Rust 架构与数据库 | 已验收 | [.github/workflows/ci.yml](../.github/workflows/ci.yml)、[scripts/ci/check_docs.py](../scripts/ci/check_docs.py)；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B0 | 提交并推送分支 `b0/baseline`，等待独立复核（不合并 main） | 03 Rust 架构与数据库 | 已验收 | 分支 `b0/baseline` 已推送；整改提交 ac002ae、复验提交 651b657；CI 运行 51534888634/51534895245/51535277541/51535285864；[docs/QUALITY.md](QUALITY.md) 复验记录；未合并 main、未打 tag、未发布；验收人 05，验收日期 2026-12-24 | 2026-12-24 15:24 |
| B1 | 后端与契约：工程地基（Cargo workspace、`api`/`worker` 入口、迁移基线与账号分离）、认证会话、组织权限（模块 9）、设置基座（模块 15）、公共契约与集成测试基座（幂等、错误码、审计、编号、日历） | 03 Rust 架构与数据库 | 已验收 | 分支 `b1/platform`；实现提交 `89e8696`（平台基线 `3482bea`，整改 `dbeb3d2`/`d735439`/`89e8696`）；台账提交 `47b9579`；复验提交 `86ae85f`（[docs/QUALITY.md](QUALITY.md) §11 复验通过，R11/R12 关闭、无回归）；CI 运行 `51578017346`/`51578382876`（文档、Rust fmt/clippy -D warnings/build/迁移校验/账号分离/真实 PG18 测试 8 集成+16 单元=24 项全部通过）；[apps/api/tests/b1_integration.rs](../apps/api/tests/b1_integration.rs)；追加迁移 [migrations/20261224000300_b1_round3.sql](../migrations/20261224000300_b1_round3.sql) 与回退脚本 [scripts/db/b1_round3_rollback.sql](../scripts/db/b1_round3_rollback.sql)；验收人 05，验收日期 2026-12-24；未合并 main、未打 tag、未发布 | 2026-12-24 19:52 |
| B1 | 前端：PC 后台（Vue 3 + Vite + TS + Element Plus，工作目录 `apps/admin-web`）：登录/MFA/CSRF/Cookie 会话、组织与权限（含交接、账号、角色规则、权限矩阵核验）、空间切换、系统设置（主体/参数/字典/日历例外/初始化档案/站点配置） | 04 多端前端工程师 | 已验收 | 复验提交 `e94c468`（[docs/QUALITY.md](QUALITY.md) §12 复验通过）；验收人 05，验收日期 2026-12-24；三组 CI 运行 `51591889012`/`51594957812`/`51595339603`；文档更正提交 `f096ea0`（B1-ACC-01/02 已更正，B1-ACC-03 登记已知缺口）。已完成对后端修复 `4f996ef`（文档 `7de9fc3`，其后端 CI `51591889012` 全绿）的前端适配：CSRF 改用 `auth/me.csrf` 刷新恢复、`GET /auth/csrf` 自动恢复与空间切换响应头 `X-CSRF-Token`（遇 `CSRF_FAILED` 强制重取并沿用同幂等键自动重试一次）；去掉日历例外回显受限告警与岗位角色 404 回执缓存兜底（改由 `API-09-058` 服务端列表回读）；最后管理员停用改为**真实后端 409 验证**（`status=409, code=09_027_LAST_ADMIN, elapsedMs=392, afterMe=200, denyAuditRows=1`，已完全替代原模拟响应）。本地门禁：`vue-tsc`/`vite build` 通过，Vitest **9 个文件 58 项测试通过**（核心 lib/stores 行覆盖 97.7%、分支 89.94%，门槛 ≥80%）。全新干净 PostgreSQL 18 库 + 基于 `4f996ef` 重编的真实 `hope-api` + Chromium 回归 **50/50 项通过**，`simulatedHttpResponses=0`（0 个模拟 HTTP 响应接口；刷新后直接写 200；切换后立即二次切换 200；日历月历“调休上班”与明细回显；G05 回显“销售”）。35 张本轮干净截图与 JSON 在可核验共享证据目录 `/home/trae/b1-frontend-evidence/`；详见 [docs/TECH.md](TECH.md) §10.2（当前状态列）、§10.3、§11.4。本轮适配实现提交与 CI：`8fea3a068ffaaf138889885b1511996ccf0d9c96`（[CI 运行 51594957812](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/51594957812) 四任务全部 `success`：Node（pnpm 10.12.4 + Node 24）frozen-lockfile、`typecheck`、9 文件 58 项测试与覆盖门槛、`vite build` 通过；Rust 配置未改且格式/clippy/迁移校验/24 项测试（8 集成 + 16 单元）全过，前端 58 项另计）。未关闭缺口按要求保留：`B1-FE-03`（logout 清 Cookie，见已知边界）、`B1-FE-05`（主体隔离待 02 裁决，见 B1-FE-B03）、`B1-R13–R16` 与 outbox 投递边界及 `B1-FE-07–11` 非阻断差异；已随后端修复行一并验收。 | 2026-12-24 21:46 |
| B1 | 后端修复：前端联调暴露 B1-FE-01/02/04/06（写事务自锁死锁、CSRF 恢复、日历例外列表、岗位默认角色回读） | 03 Rust 架构与数据库 | 已验收 | 复验提交 `e94c468`（[docs/QUALITY.md](QUALITY.md) §12 复验通过）；验收人 05，验收日期 2026-12-24；三组 CI 运行 `51591889012`/`51594957812`/`51595339603`；分支 `b1/platform`；修复提交 `4f996ef662d178e32e51d503844b2a1c36da3155`（逐项修复位置与测试见 [docs/TECH.md](TECH.md) §10.3）；本地门禁通过：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets`、`cargo test --workspace --all-features`（8 集成 + 16 单元 = 24 项，含 5 秒超时断言、CSRF 正负向、例外日列表/详情回读、岗位默认角色回读与权限目录 `API-09-058`）；范围外只登记未改：B1-FE-03、B1-FE-05、B1-R13–R16、outbox 适配器；前端适配交 04；文档更正提交 `f096ea0`；未合并 main、未打 tag、未发布 | 2026-12-24 21:46 |
| B1 | 批次整体（含后台页面与前端工作区：Nuxt/后台工作区、PC 后台页面） | 待派工 | 已验收 | 随 B1 前端行与 B1 后端修复行一并验收：复验提交 `e94c468`（[docs/QUALITY.md](QUALITY.md) §12 复验通过），验收人 05，验收日期 2026-12-24，三组 CI 运行 `51591889012`/`51594957812`/`51595339603`；后端与契约（见上）已验收；B1-FE-03、B1-FE-05 与 B1-R13–R16、outbox 投递边界、B1-ACC-03 作为已知边界带入后续批次（[docs/TECH.md](TECH.md) §10.1/§10.3）；未合并 main、未打 tag、未发布 | 2026-12-24 21:46 |
| B2 | 获客与销售：官网管理（1）、CRM 客户管理（2）、工作台待办联动（13）及 §18 联动验收 | 03 Rust 架构与数据库 | 待验收 | 分支 `b2/backend`（从 `b1/platform` 787687e 新建，未合并 main、未打 tag、未部署、未接生产库）；实现提交 `7227f76`（首版）及联调补充提交 `edc55a9`；CI 运行 `51607375080`（首版四任务 success）及补充运行 `51624253234`（四任务 success）；范围：模块 01/02 核心 + 模块 13 CRM 待办子集 + B1 收口（FE-03/FE-05/R13–R16）+ 02 P0 A 最小补充（P0-2 报价投递确认、P0-3 最小产品表/上传下载导出、P0-4 协作申请/归属申诉/线索合并/删除申请/人工核实、P0-5 主体初态停用）+ 字段权限与前端权限目录 fail-closed、sales 规则、TBD-32 枚举；迁移 0004/0005 与回退脚本；契约见 [docs/TECH.md](TECH.md) §12、映射见 [需求追踪矩阵](traceability/需求追踪矩阵.md) §2.1/§2.2；测试：Rust 单元 23 + 集成 18（b1_integration 8 + b2_integration 10，真实 PostgreSQL 18 隔离库全绿）；含公开接口 Host/Origin 同源与站点运行态安全加固、API-01-002/006/007/008/024/025/026~028/029 公开能力补齐、0006 迁移与回退、G02/G04/G05 决策（TECH §13）；顺延项按 P0-1 登记 TECH §12.7；交 05 独立验收前不自行转已验收 | 2026-12-24 22:50 |
| B2 | 官网前台公开端：Nuxt 4 SSR（域名解析、已发布快照渲染、UI-01-01～12、SEO/分享卡、portal_policy 菜单与站点切换、获客表单幂等/UTM/防重/附件核验、访客会话咨询与 REST 轮询降级、站内搜索、301/302、客户中心守卫与 no-store 占位），不含客户中心业务页与 PC 后台 | 04 多端前端工程师 | 待验收 | 分支 `b2/web`（已合并 `origin/b2/backend` 实现 `edc55a9`/文档 `e66f020`，合并提交 `117ad70`；未合并 main、未打 tag、未部署；仅改 `apps/web` 与 `TECH.md`/`PROGRESS.md`，后端、`migrations`、`apps/admin-web` 零改动）。按 [docs/TECH.md](TECH.md) §13.2/§13.3 完成 6 项收口（说明见 §14.2）：① 公开写请求 BFF 透传原始 `Host`（含端口）与 `Origin`/`Referer`，删除 BFF 自造 `01_025_ORIGIN`/维护态 `01_003_FORM`/`01_004_SITE` 兜底拦截，后端真实 `403 ORIGIN_FORBIDDEN`/`409 SITE_UNAVAILABLE` 原样透传并在 `LeadForm`/`ConsultService`/`StatusPage` 展示真实码；② 站内搜索直连 `GET /public/search`（`o:` 游标、`01_002_KEYWORD`），删除快照降级代码与提示；③ 咨询走 `POST /public/visitor-sessions`（`hope_visitor` Cookie，HTTP 协议去 Secure 供本地回传）+ `/public/chats` 与消息收发，`/socket` 遇 426 切 REST 轮询并明确提示实时性受限，坐席在线回复未开放如实说明不伪造；④ 附件走 `/public/uploads` → `complete`（`digest`+`content_base64`+`If-Match`）→ `result` 三步核验，保留类型与 ≤2MB 校验，仅核验通过写 `file_id`、不展示公开下载地址；⑤ `render_page` 改按 `blocks[{code,revision,props}]`、`seo{description,canonical,robots}` 渲染（`audience` 读区块 `props.audience`），新增 Nuxt SSR 中间件调 `GET /public/redirects` 返回真实 301/302+`Location`；⑥ `01_003_FORM`/`01_004_REVISION` 双码处理不变。本地门禁（Node 24 + pnpm frozen-lockfile）typecheck/test（14 文件 **141** 项通过，`shared/utils` 行覆盖 97.54%/分支 86.84%，admin-web 58 项原样通过）/build 全过，文档/sha256/cargo fmt 通过；全新干净 PostgreSQL 18.7 + 未改后端编译的真实 `hope-api` + Nuxt `.output` + Chromium 联调结果与截图见 `artifacts/b2-web-evidence/` 及共享目录 `/home/trae/b2-web-frontend-evidence/`（E2E 汇总数、实现提交与 CI 运行号见交付汇报，验收后回填）；交 05 独立验收前不转已验收 | 2026-12-25 00:56 |
| B3 | 签约与履约：合同管理（3）、项目交付（4）、工单管理（5）及 §19 验收 | 待派工 | 未开始 | — | 2026-12-24 14:46 |
| B4 | 财务与激励：财务与客户对账（6）、产品与软件资产管理（7）、业绩与销售提成（8）及数值复核 | 待派工 | 未开始 | — | 2026-12-24 14:46 |
| B5 | 流程、知识与智能：自定义审批中心（10）、企业知识库（11）、AI Agent 智能体（12） | 待派工 | 未开始 | — | 2026-12-24 14:46 |
| B6 | 协同分析、运行管理与验收发布：工作台与消息中心（13）、数据报表（14）、系统设置收口（15）、商业授权与私有化部署（16）、§17–21 端到端验收 | 待派工 | 未开始 | — | 2026-12-24 14:46 |

## 阻断与待决策

| 编号 | 事项 | 影响范围 | 责任/呈报 | 状态 | 北京时间更新时间 |
|---|---|---|---|---|---|
| B1-FE-B01 | 后端 `svc_try!` 在业务写事务 `tx` 未回滚时 `record_rejection` 另连插入 `sys_audit` 触发跨连接自锁死锁（锁取证：17556 `idle in transaction` 持 `iam_account` 行锁，15608 插审计 `blockers={17556}`，后续登录 `UPDATE iam_account` 连锁阻塞），详见 [docs/TECH.md](TECH.md) §10.2 B1-FE-01 | 最后管理员停用（`09_027_LAST_ADMIN`）等「持 `iam_account` 行锁后被拒」路径接口挂起，并扩散阻塞该账号登录 | 03 修复、05 复验；前端真实 409 子项待 04 适配后复验 | 已关闭（05 独立复验通过：复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12；04 真实后端复测最后管理员停用 409 `09_027_LAST_ADMIN`、不挂起，后续 `/auth/me` 200、拒绝审计落库；前端不再使用模拟 409） | 2026-12-24 21:46 |
| B1-FE-B02（原 FE-02 CSRF 恢复缺失；FE-03 退出清 Cookie 已拆分至「已知边界」B1-FE-03 保持登记） | FE-02：`GET /auth/csrf`、`auth/me.csrf` 与空间切换响应头 `X-CSRF-Token` 后端 `4f996ef` 已补齐；FE-03 属范围外仅残留服务端已失效 Cookie（访问 me 返回 401） | FE-02 修复后刷新/切换后的写能力恢复（已由 04 实测闭环）；FE-03 浏览器 Cookie 残留不影响服务端会话失效 | 03 已修 FE-02、04 已适配；FE-03 待负责人/02 决定后续批次 | FE-02 **已关闭（05 独立复验通过：复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12）**：`me.csrf`、`GET /auth/csrf` 与切换响应头 `X-CSRF-Token` 三来源接入并支持自动重试；实测刷新后直接写 200、切换后二次切换 200。FE-03 保持非阻断登记于下方「已知边界」B1-FE-03 | 2026-12-24 21:46 |
| B1-FE-B03 | Staff `isolation_ok` 强制主体等于主岗主体，`sys_entity` 目标隔离键又取主体自身 id，新建其他主体成功返回后立即不可见、不可流转 403（[docs/TECH.md](TECH.md) §10.2 B1-FE-05） | UI-15-01 多签约主体登记后跨主体管理、默认主体改为其他主体的语义 | 03 按 03 建议修复、05 复验 | B2 已修复：`sys_entity`/`sys_profile` 改组织管理类资源按 `org_admin` 规则与主体范围控制；新增可见/停用启用/默认主体切换测试；P0-5 新主体初态停用；待 05 验收（[docs/TECH.md](TECH.md) §12.3） | 2026-12-24 22:50 |
| B1-FE-B04 | `sys-calendar-day` 列表鉴权资源名与目录/规则不一致返回 403（写入 200 成功），`org-position-role` 未进 `map_resource` 返回 404（[docs/TECH.md](TECH.md) §10.2 B1-FE-04/06） | 日历例外日回显与月历标记、岗位默认角色既有配置回读 | 03 修复、04 适配前端、05 复验 | 已关闭（04 已适配：去除日历例外“回显受限”专用告警，改通用错误提示并按服务端回显月历与明细；去除岗位角色 404 回执缓存兜底，改用 `API-09-058` 服务端列表初始化“变更前”并保存后重读。真实浏览器实测例外列表回读与月历“调休上班”、API-09-058 200 及重开 G05 回显“销售”。05 独立复验通过：复验提交 `e94c468`，[docs/QUALITY.md](QUALITY.md) §12） | 2026-12-24 21:46 |

> 补充（04 前端 B2 官网公开端，详见 [docs/TECH.md](TECH.md) §14.4）：后端 `edc55a9` 已补齐公开同源/运行态校验、API-01-002 检索、API-01-025 访客会话、API-01-006~008 消息、API-01-024 426 轮询、API-01-026~028 附件与 G02/G05 字段与跳转，前端已收口接入，原 B2-WEB-G01 路由缺失、G03 后端无同源/维护拦截、G05 无跳转执行缺口已关闭或后端已修。剩余未补项与本轮新发现按 §13.5/§14.4 登记：WebSocket 实时推送（426 轮询）、API-01-005 访问事件、人工坐席后台在线回复、附件病毒扫描/对象存储直传仍顺延；另实测发现两点交 03/02/负责人确认：① `route_crm=true` 表单缺联系方式现返回 `422 INVALID_FIELD` 并回滚（0 落库，与旧 S18-N02 `process_state='failed'` 留存口径不同）；② `public_search` 过滤的 `payload->>'audience'` 未由 `create_release` 写入顶层，关键词命中受限页区块文本时检索可能返回其标题/路径摘要（SSR 正文块仍有 customer 会话拦截）。**部署强制要求不变**：`hope-api` 不得直接暴露公网，入口须保留原始 `Host` 与 `Origin`/`Referer` 并由网关拒绝未知 Host。



> 来源：05 第三轮复验（[docs/QUALITY.md](QUALITY.md) §10）与 05 本轮复验（[docs/QUALITY.md](QUALITY.md) §12.3）确认的非阻断边界，以及负责人批准方案 A 时明确范围外只登记的 B1-FE-03；处理批次/部署前要求详见 [docs/TECH.md](TECH.md) §10.1 与 §10.3。

## 已知边界（非阻断，已登记）

> 来源：05 第三轮复验（[docs/QUALITY.md](QUALITY.md) §10）与 05 本轮复验（[docs/QUALITY.md](QUALITY.md) §12.3）确认的非阻断边界，以及负责人批准方案 A 时明确范围外只登记的 B1-FE-03；处理批次/部署前要求详见 [docs/TECH.md](TECH.md) §10.1 与 §10.3。

| 编号 | 边界/限制 | 影响范围 | 处理批次或要求 | 状态 | 北京时间更新时间 |
|---|---|---|---|---|---|
| B1-ACC-03 | 测试缺口（05 复验 §12.3 登记，非阻断）：新增 `sys_calendar_day`/`org_position_role` 两资源未单列越权 403 负向集成用例（代码鉴权路径正确）；e2e 未单列受限账号直访受限 URL 的 403 项；`simulatedHttpResponses: 0` 为脚本常量而非自动计数（脚本无 HTTP mock） | 后端越权负向与前端受限直访的测试覆盖 | 后续批次补测试（本轮不改代码）：`b1_integration.rs` 补两资源普通员工/受限范围越权 403 负向用例；`run-e2e.mjs` 补受限账号直访受限路由 403 项并将 `simulatedHttpResponses` 改为自动计数 | 待后续批次补强（已登记） | 2026-12-24 21:42 |
| B1-FE-03 | `POST /auth/logout` 成功撤销会话但不发送清除 Cookie 响应头，旧 Cookie 残留（服务端已失效，`/auth/me` 返回 401）（[docs/TECH.md](TECH.md) §10.2/§10.3 B1-FE-03） | 浏览器退出后 Cookie 清理 | 待负责人/02 决定，后续批次在 `logout` 响应补 `Set-Cookie: hope_session=; ... Max-Age=0`；本轮范围外只登记未改 | 待后续批次（已登记） | 2026-12-24 21:10 |
| B1-R13 | 员工 `allowed_customer_ids` 未填充，员工对 `iam_member` 等客户归属对象一律被拒（过度收紧，非越权） | 员工侧客户成员管理 | B2 已按有效规则 `scope_spec.customer_ids` + `crm_collaborator` 填充并补正向测试（`it_b1_r13_r14_r16_closure`）；已修复待 05 验收 | 已修复待验收 | 2026-12-24 22:50 |
| B1-R14 | 未知账号登录失败（`account_id` 为空）与客户事件（`entity_id` 为空）对审计员不可见（可见性不足，非泄露） | 审计查询可见性 | B2 已按站点闭合补身份域可见性并补审计 API 测试（`it_b1_r13_r14_r16_closure`）；已修复待 05 验收 | 已修复待验收 | 2026-12-24 22:50 |
| B1-R15 | `switch_context` 会话绑定站点时只能沿用原站点，未实现 G08 跨站一次性码兑换；切换响应无 `row_version`/ETag，幂等重放不可达 | 跨站切换与幂等体验 | B2 已实现 API-09-025/026 一次性码兑换（同键重放不新建会话）与 `switch_context` `row_version`/幂等重放（`it_b1_r15_site_code_and_switch_idempotent`）；已修复待 05 验收 | 已修复待验收 | 2026-12-24 22:50 |
| B1-R16 | `redact_json` 敏感键表未含 `legal_no/billing`；当前实体审计未写这两字段，存在后续回归风险 | 脱敏键表 | B2 已补 `legal_no/billing/tax_no` 键表与单测及实体审计脱敏断言（`it_b1_r13_r14_r16_closure`）；已修复待 05 验收 | 已修复待验收 | 2026-12-24 22:50 |
| 投递边界 | `sys_delivery_outbox` 明文落盘一次性凭据；默认 `OutboxDelivery` 只落库不实际发送短信/邮件/OTP | 生产凭据投递 | **部署前必须替换真实带外投递适配器**并制定 outbox 访问控制/保留期/清理策略；禁止生产使用默认 outbox 适配器 | 部署前必须替换 | 2026-12-24 19:05 |
| B1-FE-DIFF | 前端联调发现的其余非阻断文档/契约差异：列表无游标分页与 Query 过滤（前端本地筛选分页 20 条）、`/ops/records/sys-setting` 路径差异、`ReparentDept` 不收 `reason`、`expected_version`/`If-Match` 口径差异、`field_modes` 枚举与返回结构、`contexts` 的 `host/company` 取值、交接 A01 不自动生成明细与无 API-09-024、参数草稿不可取消、任职无结束接口、权限目录覆盖不全等（[docs/TECH.md](TECH.md) §10.2 B1-FE-07–B1-FE-11） | 对应页面的查询参数、差异展示与边界子动作 | 前端已按后端真实契约适配并在页面说明；后续由 03/02 对齐文档或实现 | 已适配（待后续批次对齐契约） | 2026-12-24 20:50 |

## 状态口径

- **未开始**：尚未启动或未获授权。
- **进行中**：已获授权且正在实施，尚无独立验收结论。
- **待验收**：实施完成并附证据，等待 05 独立验收或负责人复核。
- **已验收**：独立验收通过并留存证据（须注明验收人与验收日期）。
- **阻断**：存在文档缺失/冲突、依赖未就绪或高风险未解，已记录出处、影响与呈报对象；阻断期间不推进关联项。

## 汇报约定

- 有进展时于北京时间 18:00 汇总；未设定时器则在下次会话注明补报。
- 先结论，再列已验收数 / 确认数、证据、负责人、阻塞影响、下一步及有依据的预计时间。
- 模拟与实测、实现与验收分开标注，禁止虚报。
