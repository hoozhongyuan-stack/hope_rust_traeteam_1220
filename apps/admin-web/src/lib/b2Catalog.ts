import { containsUnsafeMarkup, isSafeInternalRedirect } from '@/lib/b2Permissions'

export interface FormalPageEntry {
  uiCode: string
  name: string
  domain: '模块 01 官网管理' | '模块 02 CRM 客户管理' | '模块 13 CRM 待办子集'
  realmKind: 'visitor' | 'customer' | 'staff'
  path: string
  perm?: string
  anyPerms?: string[]
  summary: string
}

function visitorPage(uiNum: number, title: string, summary: string, perm = 'API-01-083'): FormalPageEntry {
  const uiCode = `UI-01-${String(uiNum).padStart(2, '0')}`
  return {
    uiCode,
    name: title,
    domain: '模块 01 官网管理',
    realmKind: 'visitor',
    path: `/cms/visitor-pages/${uiCode.toLowerCase()}`,
    anyPerms: perm ? [perm] : undefined,
    summary,
  }
}

export const MODULE1_PAGES: FormalPageEntry[] = [
  visitorPage(1, '品牌首页', '深蓝科技主题、首屏主视觉、多级导航与预约演示入口；后台侧提供已发布快照/草稿核对预览（公开 SSR 属 Nuxt 前台任务）。'),
  visitorPage(2, '产品目录与版本对比', '分类、公开版本勾选对比、价格模式（公开定价/起售价/面议/隐藏）与严禁展示底价/成本核对。'),
  visitorPage(3, '软件产品详情', '产品首屏、锚点目录、能力套餐、关联方案与预约预选（带入 product_id 意向）。'),
  visitorPage(4, '行业方案与案例库', '行业/场景筛选、16:9 封面卡、匿名案例去实名与公开授权边界核对。'),
  visitorPage(5, '方案与案例详情', '背景目标、实施方案、成效与关联产品链接有效性及授权下架边界核对。'),
  visitorPage(6, '新闻动态与资料列表', '多级栏目导航、置顶/推荐、可抓取分页链接与资料下载绑定表单边界核对。'),
  visitorPage(7, '文章及企业介绍单页', '唯一 h1、760px 正文宽、目录高亮、audience 登录/指定对象访问与 XSS 清洗核对。'),
  visitorPage(8, '推广落地页', '活动首屏、SM0117-1 投放窗口派生状态（planned/active/ended）与窗口外停止收集表单核对。'),
  visitorPage(9, '站内搜索', '本站已发布公开内容检索边界、分页重置与零结果建议核对（公开搜索 API-01-002 已在后端挂载并过滤受限 audience；公开检索展示归 Nuxt 前台任务，后台仅做本地快照核对）。'),
  visitorPage(10, '咨询与演示预约', '按已启用表单服务端发布版字段渲染的真实提交沙盒：consent、revision/If-Match、幂等键与仅公开回执核对。'),
  visitorPage(11, '在线客服与人工咨询', 'AI 未启用时按「人工咨询/离线留言」降级展示（不假机器人回复）；核对 cms_chat 真实状态或留言入口说明。'),
  visitorPage(12, '维护及页面不可用', '站点维护中 / 页面下架调整 / 404 / 未登记域名四种状态页预览与维护期关闭一切表单写入核对。'),
  {
    uiCode: 'UI-01-13',
    name: '客户服务中心首页',
    domain: '模块 01 官网管理',
    realmKind: 'customer',
    path: '/portal/home',
    perm: 'API-09-087',
    summary: '客户企业/站点上下文、portal_policy 开放菜单（未交付模块不放假入口）与对客报价查询入口。',
  },
  {
    uiCode: 'UI-01-14',
    name: '站点管理与品牌资料',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/sites',
    perm: 'API-01-083',
    summary: '站点列表、新建/复制、基础资料与 SEO、品牌与客户入口（G29 整组替换）、SM0101-1 状态流转与快照核对。',
  },
  {
    uiCode: 'UI-01-15',
    name: '域名与访问策略',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/domains',
    perm: 'API-01-084',
    summary: '域名申请绑定、跳主域/证书引用修改（PATCH）、复验 sm0102-1-a04、解绑 a05~a07 与设/切主域 a08（仅 verified 可切主域）均已放开。',
  },
  {
    uiCode: 'UI-01-16',
    name: '页面及导航管理',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/pages',
    perm: 'API-01-085',
    summary: '栏目树建档、资料与 position 排序 PATCH、启停（sm0107-1）与页面建档/资料修改/SM0103-1 手工上下架/回收/恢复、装修版本入口。',
  },
  {
    uiCode: 'UI-01-17',
    name: '双端可视化装修',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/decorations',
    perm: 'API-01-088',
    summary: '三栏组件树/可缩放 PC-H5 画布/属性面板、键盘上下移动与撤销重做、6 套主题、草稿保存与版本提审/审核、快照预览。',
  },
  {
    uiCode: 'UI-01-18',
    name: '内容与模型编排',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/contents',
    perm: 'API-01-090',
    summary: '模型与内容主档（draft/active/archived）+ 内容版本（SM0110-1）双维度区分、价格模式与案例脱敏提示、版本编制与流转。',
  },
  {
    uiCode: 'UI-01-19',
    name: '素材中心',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/media',
    perm: 'API-01-083',
    summary: 'cms_media 台账与引用明细、真实受控上传（SHA-256）+ POST /staff/media 登记入素材库、逐次鉴权下载；标签/替换/回收顺延说明。',
  },
  {
    uiCode: 'UI-01-20',
    name: '获客表单与咨询记录',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/forms',
    perm: 'API-01-098',
    summary: '表单字段库/预览/转交规则设计器、版本启停、原始咨询掩码展示与重试/判无效、crm_inquiry 人工核实（确认新建/追加/无效）。',
  },
  {
    uiCode: 'UI-01-21',
    name: '渠道推广与费用',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/campaigns',
    perm: 'API-01-083',
    summary: '推广活动创建（返回服务端跟踪 url）与窗口派生、渠道费用十进制登记（cost_no 去重）、弹窗启停放开；弹窗新建与 B6 报表顺延说明。',
  },
  {
    uiCode: 'UI-01-22',
    name: 'SEO规则与巡检',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/seo',
    perm: 'API-01-083',
    summary: 'SEO/跳转规则新建与启停、202 巡检受理并轮询 jobs/{id}/progress、问题忽略/重开；A01 系统复检边不开放人工假修复。',
  },
  {
    uiCode: 'UI-01-23',
    name: '客服坐席台',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/chat-desk',
    perm: 'API-01-083',
    summary: '坐席转接/接入/结束（SM0123-1）、本人承接人工回复（If-Match 校验）与 transcript 正文接口；AI 未启用顺延 B5 与真实留资通道。',
  },
  {
    uiCode: 'UI-01-24',
    name: '发布与恢复',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/releases',
    perm: 'API-01-094',
    summary: '版本时间线、路由清单明细、ready 候选勾选与首页唯一/未审核预检、原子发布确认、恢复历史新建批次（rollback_id）与快照验证。',
  },
  {
    uiCode: 'UI-01-25',
    name: '我的企业与成员',
    domain: '模块 01 官网管理',
    realmKind: 'customer',
    path: '/portal/company',
    perm: 'API-09-087',
    summary: '客户会话真实读取本企业成员（API-01-132）、编辑部门/职务（133）与停用（134，禁自停/最后一名保护）；邀请注册顺延模块 09。',
  },
  {
    uiCode: 'UI-01-26',
    name: '资料下载中心',
    domain: '模块 01 官网管理',
    realmKind: 'customer',
    path: '/portal/downloads',
    perm: 'API-09-087',
    summary: '原单分组资料开放范围说明与受控文件下载原则；原单附件开放列表接口（API-15-028）未挂载如实空态，不暴露私密文件。',
  },
  {
    uiCode: 'UI-01-27',
    name: '我的续费',
    domain: '模块 01 官网管理',
    realmKind: 'customer',
    path: '/portal/renewals',
    perm: 'API-09-087',
    summary: '永久使用权与周期服务期限分卡原则、续费意向幂等与「不自动签合同/扣款/延期」红线；权益源（模块 07 B4）与 G09 未开放如实展示。',
  },
]

export const MODULE2_PAGES: FormalPageEntry[] = [
  {
    uiCode: 'UI-02-01',
    name: '销售工作台',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/workbench',
    anyPerms: ['API-02-078', 'API-13-003'],
    summary: 'CRM 待办卡片、今日计划与首跟倒计时、可见商机/有效报价统计；目标/签约/回款/提成等跨模块未开放指标显示「—」不伪造。',
  },
  {
    uiCode: 'UI-02-02',
    name: '线索池及建档',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/leads',
    perm: 'API-02-078',
    summary: '二维状态（业务 status × 归属 assignment）独立徽标、意向产品、主管批量分配逐项回执与失败重选、精确尾码流转、入池、合并、撞单提示。',
  },
  {
    uiCode: 'UI-02-03',
    name: '公海及自动分配',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/pools',
    perm: 'API-02-078',
    anyPerms: ['API-02-078', 'API-02-005'],
    summary: '公海池新建/启停与行锁领取（含并发 409 移除）；分配规则与成员新建、权重/上限配置与启停（all_authorized 主管/管理员）已放开。',
  },
  {
    uiCode: 'UI-02-04',
    name: '线索转化向导',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/conversions',
    perm: 'API-02-006',
    summary: '仅 valid 线索可转化；新建/关联互斥；转化→补联系人→按需建商机分步幂等编排，部分失败只重试未完成步、409 定位原转化记录。',
  },
  {
    uiCode: 'UI-02-05',
    name: '客户档案及全景',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/customers',
    perm: 'API-02-079',
    summary: '登记/查重信用代码冲突/集团上级、五维独立状态徽标、全景接口掩码联系人、分 Tab 子区块独立鉴权与 403 无查看权限展示、删除申请进回收站。',
  },
  {
    uiCode: 'UI-02-06',
    name: '联系人与企业关系',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/contacts',
    perm: 'API-02-079',
    anyPerms: ['API-02-079', 'API-02-110'],
    summary: '多联系渠道服务端掩码、PATCH 姓名/首选方式与安全全量替换渠道（禁传掩码）、SM0205-1 在职核实/离职（取消主联系人，left 终态）；G28 联系人不等于账号。',
  },
  {
    uiCode: 'UI-02-07',
    name: '归属与重复客户处理',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/ownership',
    perm: 'API-02-079',
    anyPerms: ['API-02-079', 'API-02-060'],
    summary: '归属流水、主管直授与员工申请分开、保护期/转交、SM0216-1（禁自批/仅本人撤回）、SM0217-1 撤销协作及客户合并 merge-requests 真实提交与合并迁移。',
  },
  {
    uiCode: 'UI-02-08',
    name: '跟进记录与计划',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/follows',
    perm: 'API-02-095',
    anyPerms: ['API-02-095', 'API-02-014'],
    summary: '实际跟进分类回执（actual_attempt/is_valid 服务端判定）、首次尝试/首次响应/7天有效沟通口径、补录双时间、追加更正、计划完成须关联同对象跟进。',
  },
  {
    uiCode: 'UI-02-09',
    name: '销售流程配置',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/pipelines',
    perm: 'API-02-100',
    anyPerms: ['API-02-100', 'API-02-015'],
    summary: '流程新建/启停（sm0221-1）与阶段新建（概率 0..1 精确十进制、won=1/lost=0）已放开（all_authorized）；标准阶段参考表。',
  },
  {
    uiCode: 'UI-02-10',
    name: '商机看板与阶段推进',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/opportunities',
    perm: 'API-02-100',
    summary: '阶段泳道看板（列宽 288、金额十进制汇总）、新建商机、拖拽仅预览弹抽屉确认（禁手工 won、跳阶/资料校验失败归位）、暂停/激活/输单与轨迹。',
  },
  {
    uiCode: 'UI-02-11',
    name: '产品演示日程',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/demos',
    perm: 'API-02-100',
    anyPerms: ['API-02-100', 'API-02-078'],
    summary: '真实 crm_demo 日程（日/周/月与 7 态）、预约演示（API-02-017）、改期生成 prior_id 新场次（API-02-024）与 SM0227-1 六动作已放开。',
  },
  {
    uiCode: 'UI-02-12',
    name: '报价编制与发送',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/quotes',
    perm: 'API-02-105',
    summary: '版本列表与双版差异对比、明细行精确十进制预览与编制新版本、免审出具/送审/作废、当前有效版本投递到联系人并生成投递记录。',
  },
  {
    uiCode: 'UI-02-13',
    name: '查看与确认报价（只读视图）',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'customer',
    path: '/crm/quotes/view',
    anyPerms: ['API-02-105', 'API-02-136'],
    summary: '客户会话调 API-02-020 真实投递报价视图、员工侧白名单投影客户确认只读预览；不回显内部成本/底价/审批意见，不代客提交确认。',
  },
]

export const MODULE13_PAGES: FormalPageEntry[] = [
  {
    uiCode: 'UI-13-01',
    name: '我的工作台（CRM 待办卡片）',
    domain: '模块 13 CRM 待办子集',
    realmKind: 'staff',
    path: '/desk/workbench',
    perm: 'API-13-003',
    summary: 'CRM 待办卡片区固定默认布局、必办卡不可隐藏、个人/团队视图切换权限不扩大、卡片钻取与手动/返回刷新。',
  },
  {
    uiCode: 'UI-13-03',
    name: '个人与团队待办',
    domain: '模块 13 CRM 待办子集',
    realmKind: 'staff',
    path: '/desk/todos',
    perm: 'API-13-003',
    summary: '本人可办待办、到期分组筛选与游标/筛选重置语义、右侧原单实时鉴权摘要（失权清缓存）、去办理跳原单不在此处办结。',
  },
]

export const ALL_B2_FORMAL_PAGES: FormalPageEntry[] = [...MODULE1_PAGES, ...MODULE2_PAGES, ...MODULE13_PAGES]

export function findFormalPage(uiCode: string): FormalPageEntry | undefined {
  return ALL_B2_FORMAL_PAGES.find((p) => p.uiCode.toUpperCase() === uiCode.toUpperCase())
}

// ---------------- 契约缺口与顺延登记（代码核对实证，单一事实源供 UI 与文档共用） ----------------

export interface ContractGapItem {
  code: string
  level: '部分阻断' | '契约缺口' | '顺延项' | '文档差异'
  title: string
  uiCodes: string[]
  formalRef: string
  evidence: string
  handling: string
  /** 若已随后端版本修复解除，记录解除版本（此类记录不进入活动 CONTRACT_GAPS，不显示为阻断）。 */
  resolvedIn?: string
}

/** 负责人/TECH §14.5 明确的顺延范围（前端保持禁用说明，绝不伪造成功）。 */
export interface DeferredScopeItem {
  key: string
  title: string
  uiHint: string
  reason: string
  batch: string
}

export const DEFERRED_SCOPE_ITEMS: DeferredScopeItem[] = [
  {
    key: 'scheduled-release',
    title: '定时发布（定时发布调度与 Worker）',
    uiHint: '发布页定时发布时间选择禁用并注明「仅即时发布」，服务端不读 scheduled_at 生效调度',
    reason: '需独立调度 Worker、发布队列与失败重试/取消语义；cms.rs publish_scheduled 仍为空实现，create_release 立即生效',
    batch: 'B3/B4 独立调度批次',
  },
  {
    key: 'pdf-excel-export',
    title: 'PDF / Excel 导出',
    uiHint: '导出对话框仅开放 CSV（4 类支持对象），PDF/Excel 按钮禁用说明',
    reason: '需服务端文档渲染、模板字体与导出队列；当前仅 P0-3 CSV 受控导出',
    batch: 'B6（模块 15 完整导出批次）',
  },
  {
    key: 'oss-direct-upload',
    title: '对象存储真实直传（预签名/分片）',
    uiHint: '文件上传沿用受控 base64 + SHA-256 核验最小链路并注明非 OSS 直传',
    reason: '依赖 OpenDAL OSS/内网对象存储适配与部署凭据；当前落 sys_file_blob 受控存储',
    batch: '部署准备批次（B6/上线前）',
  },
  {
    key: 'team-todo-sse',
    title: '团队待办 SSE / 实时推送',
    uiHint: '待办页团队 Tab 禁用（不冒充团队），更新靠手动/返回刷新与 REST 查询；访客 WS 走 426 REST 轮询降级',
    reason: '需团队待办范围与推送通道基础设施；当前为个人待办与 REST 轮询降级',
    batch: 'B6（模块 13 完整待办）',
  },
  {
    key: 'approval-center',
    title: '自定义审批中心（模块 10）',
    uiHint: '报价 pending→active（sm0228-1-a03）保持禁用不绕过审批（后端已强制校验真实一次性审批单 wf_instance，无依据返回 422 02_078_APPROVAL）；送审草稿可编制但提示审批中心未开放',
    reason: '审批创建/决定/模板属模块 10 B5 全量、B2 无审批单创建接口；后端 328fef7 已补齐 A03 审批单绑定与一次性消费守卫',
    batch: 'B5',
  },
  {
    key: 'ai-service',
    title: 'AI 客服 / AI 销售助手 / 知识检索（模块 12）',
    uiHint: '坐席台与客服页常显「AI 未启用（B5）· 人工/留言降级」，不显示伪造机器人回复，不外发资料',
    reason: '模型接入、知识权限检索与降级策略属模块 12 B5 全量；本轮不接外部模型',
    batch: 'B5',
  },
]

export const EXTRA_FORM_GAP: ContractGapItem = {
  code: 'B2-FE-G16',
  level: '文档差异',
  title: '表单专属产品/分配规则/通知人/起止时间未在 CreateForm DTO 中',
  uiCodes: ['UI-01-20', 'UI-01-10'],
  formalRef: 'PRODUCT DIFF-D-07 / TBD-17；API-01-018',
  evidence: 'models.rs CreateForm 仅收 code/title/kind/fields/guard/success_action（deny_unknown_fields）；服务端 cms.rs 从 success_action.to_crm 映射写入 cms_form.route_crm（基础转交 CRM 开关可用）。',
  handling: '基础表单字段定义、mapping 白名单校验、guard 频率/窗口/验证码、success_action.message/to_crm/redirect 全部正常提交并验证 route_crm 映射；关联产品、专属分配规则 rule_id、通知目标 notify_targets、生效起止时间控件禁用并标明 TBD-17（启用动作走 sm0116-1-a01 状态机）。',
}

export const PORTAL_QUOTE_FIELDS_GAP: ContractGapItem = {
  code: 'B2-FE-G19',
  level: '文档差异',
  title: 'API-02-020 投递报价视图响应不含 status/confirmed_at/terms 字段',
  uiCodes: ['UI-02-13', 'UI-01-13'],
  formalRef: 'PRODUCT API-02-020 字段与 UI-02-13 页面说明',
  evidence: 'crates/crm/src/crm.rs portal_quote_view 返回 json!({code, revision, lines, total, valid_until, delivery_id})，未返回 status、confirmed_at、terms（且查询条件限定 current_flag=true 且 status 为 active/confirmed 且未过期）。',
  handling: '客户会话视图展示 code/revision/total/valid_until/lines 与投递凭据 presence，并明示当前可访问代表服务端判定为有效投递版本；confirmed_at 不在 API-02-020 响应中回显（报价单仅在服务端返回 confirmed_at 且 status 为 confirmed 时展示确认时间）；员工侧 UI-02-13 详情真实回读 status=confirmed/confirmed_at；旧版本被替代后访问返回 409 时隐藏报价单并显示失效提示。',
}

/**
 * 已随后端 fe33f80（3f041a5/47dfb8c 及 P2 补齐）修复或挂载解除的历史缺口记录。
 * 仅用于追溯核对与页面「已解除记录」展示，绝不进入活动阻断列表或禁用守卫。
 */
export const RESOLVED_GAPS: ContractGapItem[] = [
  {
    code: 'B2-FE-G02',
    level: '契约缺口',
    resolvedIn: 'fe33f80（TECH §14.3）',
    title: '域名改主域、跳主域修改、证书变更、复验与解绑接口未挂载',
    uiCodes: ['UI-01-15'],
    formalRef: 'TECH §14.3；SM0102-1',
    evidence: '已挂载 PATCH /staff/records/cms-domain/{id}（primary_flag 仅 verified 可切并原子清旧主域、redirect_main、certificate_ref）与 /actions/cms-domain/{id}/sm0102-1-a04/a05~a07/a08；create_domain 新建不再抢占主域。',
    handling: '已在 UI-01-15 放开：资料修改弹窗、复验（failed→pending a04）、设/切主域（verified a08）、解绑（a05/a06/a07 含主域顺位递补确认）全部走真实接口。',
  },
  {
    code: 'B2-FE-G03',
    level: '契约缺口',
    resolvedIn: 'fe33f80（TECH §14.3）',
    title: '栏目新增、启停、修改、排序接口未挂载',
    uiCodes: ['UI-01-16'],
    formalRef: 'API-01-015/056/057；SM0107-1',
    evidence: '已挂载 POST /staff/sites/{id}/directories、PATCH /staff/records/cms-directory/{id}（title/parent_id/position/terminal/page_id + If-Match）与 /actions/cms-directory/{id}/sm0107-1-a01/a02。',
    handling: '已在 UI-01-16 放开栏目建档、资料与排序编辑、上移/下移真实 position PATCH 与启停；栏目物理删除接口未定义，仅支持启停（如实说明）。',
  },
  {
    code: 'B2-FE-G04',
    level: '契约缺口',
    resolvedIn: 'fe33f80（TECH §14.3）',
    title: '页面主档 SM0103 手工上下架/回收路由未挂载',
    uiCodes: ['UI-01-16'],
    formalRef: 'API-01-043~046；SM0103-1',
    evidence: '已挂载 POST /staff/actions/cms-page/{id}/{action}（a01 draft→live、a02 offline→live 校验站点已发布、a03 live→offline 首页替代校验、a04/a05 →recycled、a06 recycled→draft 路径查重）。',
    handling: '已在 UI-01-16 按状态与前置条件放开上线/下架/回收/恢复按钮，失败由服务端拒绝并展示业务错误码。',
  },
  {
    code: 'B2-FE-G08',
    level: '契约缺口',
    resolvedIn: 'fe33f80（TECH §14.3）',
    title: '坐席会话接管/回复/结束写接口未挂载（AI 客服顺延 B5 部分另列顺延清单）',
    uiCodes: ['UI-01-23', 'UI-01-11'],
    formalRef: 'API-01-080~082/131/140；SM0123-1',
    evidence: '已挂载 /actions/cms-chat/{id}/sm0123-1-a01~a05、POST /staff/chats/{id}/replies（校验本人承接 human 会话 + If-Match + 递增 seq）、GET /staff/chats/{id}/transcript（过滤 internal，游标分页）；公开会话接口 API-01-006~008 亦已挂载。',
    handling: '坐席台已放开转接/接入/结束与回复（回复前重读会话最新 row_version），正文优先走 transcript 授权接口（失权 403 清空缓存并锁定）。AI 客服仍顺延 B5。',
  },
  {
    code: 'B2-FE-G17',
    level: '契约缺口',
    resolvedIn: 'fe33f80（TECH §14.2 P1-4）',
    title: 'crm_contact_method.value 与 crm_lead.landline 未默认掩码',
    uiCodes: ['UI-02-06', 'UI-02-02', 'UI-02-05'],
    formalRef: 'AGENTS §6、TECH §14.2 P1-4',
    evidence: '后端 authz.rs FIELD_SENSITIVE_EXACT 已增 landline/_landline，新增 apply_contact_method_modes 对 crm_contact_method.value 按 kind 掩码（hidden 移除，显式 full 明文）。',
    handling: '前端 maskSensitiveByDefault 保留为纵深防御（防止异常路径漏掩），并对 PATCH 联系渠道全量替换做「禁提交含 * 掩码值」拦截。',
  },
  {
    code: 'B2-FE-G20',
    level: '契约缺口',
    resolvedIn: 'fe33f80（TECH §14.2 G20）',
    title: '公海可领记录列表对 self_and_collab 销售返回空',
    uiCodes: ['UI-02-03'],
    formalRef: 'TECH §14.2 G20',
    evidence: '最终后端 484013b（B2-D-21）修正：仅 assignment=pool 的公海线索对 self_and_collab 销售 shared 只读/列表共享（默认掩码）；pending 待分配线索不共享，仅 all_authorized 主管/管理员可见与分配。crm_customer 仅 ownership=pool 保持共享；crm_pool 等配置标记 shared。',
    handling: '公海列表与池列表对销售正常返回；保留「按原单编号领取」作为手输对象编号的便捷入口（仍走真实行锁 claim 接口）。',
  },
  {
    code: 'B2-FE-G21',
    level: '契约缺口',
    resolvedIn: 'fe33f80（TECH §14.2 G21）',
    title: 'crm_pipeline、crm_stage 在 self_and_collab 下对销售返回空列表',
    uiCodes: ['UI-02-09', 'UI-02-10', 'UI-02-04', 'UI-02-12'],
    formalRef: 'TECH §14.2 G21',
    evidence: 'load_target 对 crm_pipeline/crm_stage/crm_route_rule/crm_route_member/crm_tag 标记 shared=true，self_and_collab 对 read/list 放行；配置写仍要求 all_authorized。',
    handling: '销售可看流程与阶段字典列表（看板阶段名称与下拉正常回显）；流程/阶段写按钮用 all_authorized 代理点裁剪，仅主管/管理员可见。',
  },
  {
    code: 'B2-FE-G22',
    resolvedIn: 'fe33f80（TECH §14.1，迁移 0007）',
    level: '部分阻断',
    title: '【已修复待 05 复验】BE-B2-IDEM-REPLAY-01：幂等重放返回整表行而非首响应 DTO',
    uiCodes: ['UI-02-13'],
    formalRef: 'AGENTS §4；TECH §14.1；复测 E2E-16',
    evidence: '后端迁移 0007 增 sys_request.response_snapshot，finish_write_snapshot 同事务落首响应 data 快照，load_replay 优先返回快照且不再附加 replayed:true（b2.rs/b2_ops.rs 全面接入）。',
    handling: '后端已修复，前端不再以「规避回放差异」为由做兜底；E2E-16 直接断言幂等重放与首响应 DTO 完全一致。projectCustomerQuote 保留作字段隔离纵深防御（非规避回放）。',
  },
  {
    code: 'B2-FE-G23',
    resolvedIn: 'fe33f80（TECH §14.1）',
    level: '部分阻断',
    title: '【已修复待 05 复验】BE-B2-CONFIRM-AUTHZ-01：报价已确认后非接收人 confirm 返回 200',
    uiCodes: ['UI-02-13'],
    formalRef: 'S16-02；TECH §14.1；复测 E2E-16',
    evidence: 'crm.rs confirm_quote 先校验 customer_id 归属与 delivery（quote_id + member_id + revoked_at IS NULL），无有效投递返回 409 02_021_STALE_QUOTE，再判断 confirmed 早退分支。非接收人确认返回 409 且响应 data=null、不含 confirmed_at。',
    handling: '后端已修复，E2E-16 正向断言非接收人对已确认报价 confirm 返回 409 02_021_STALE_QUOTE 且不含 confirmed_at；前端 UI-02-13 对 02_021_STALE_QUOTE 展示明确拒绝说明且不渲染确认时间。',
  },
  {
    code: 'B2-FE-G24',
    level: '文档差异',
    resolvedIn: '484013b（B2-D-19，TECH §14.7 第 3 项）',
    title: '【已修复】演示完成（sm0227-1-a03）未自动生成 crm_follow',
    uiCodes: ['UI-02-11'],
    formalRef: 'PRODUCT UI-02-11 完成自动有效跟进描述 vs ops.rs transition_demo',
    evidence: '后端 484013b 起 transition_demo 在 running→completed 同一事务生成 crm_follow（method=demo、outcome=completed、is_valid=true、body 取 conclusion），以 demo_id 唯一约束去重，响应返回 follow_id；确认/开始/缺席/取消不生成。',
    handling: 'DemosView 已移除 B2-FE-G24 活动告警并更新文案如实说明完成自动建跟进；E2E-31 正向断言仅生成 1 条带 demo_id 与结论的 crm_follow 且响应含 follow_id。',
  },
  {
    code: 'B2-FE-G25',
    level: '文档差异',
    resolvedIn: '484013b（必修 1，TECH §14.7 第 1 项）',
    title: '【已修复】cms-domain / cms-directory / crm-contact 单条 GET 返回 405',
    uiCodes: ['UI-01-15', 'UI-01-16', 'UI-02-06'],
    formalRef: 'routes.rs L358/370/432 vs 通用 GET /staff/records/{resource}/{id}',
    evidence: '后端 484013b 已把三条路由改为 get(records::get_cms_domain/get_cms_directory/get_crm_contact).patch(...)，复用逐对象鉴权 get_record_impl 与字段投影/掩码；E2E 断言单条 GET 200 且无权限角色访问 403。',
    handling: '已恢复直接 GET /staff/records/{resource}/{id} 单条读取（getRecordOrList/getRecordAny 直连单条接口），不再绕道列表回读。',
  }
]

export const CONTRACT_GAPS: ContractGapItem[] = [
  EXTRA_FORM_GAP,
  PORTAL_QUOTE_FIELDS_GAP,
  {
    code: 'B2-FE-G01',
    level: '文档差异',
    title: '正式页跨三端归属拆分与客户邀请/续费/下载/对客报价列表接口未开放',
    uiCodes: ['UI-01-01', 'UI-01-02', 'UI-01-03', 'UI-01-04', 'UI-01-05', 'UI-01-06', 'UI-01-07', 'UI-01-08', 'UI-01-09', 'UI-01-10', 'UI-01-11', 'UI-01-12', 'UI-01-13', 'UI-01-25', 'UI-01-26', 'UI-01-27', 'UI-02-13'],
    formalRef: 'PRODUCT.md §1.1/§3.1；TECH §13/§14.5',
    evidence: '正式 27 页含访客 12（SSR 归 Nuxt 前台任务）与客户中心 4，CRM 13 含 UI-02-13 客户页。成员列表/编辑/停用（API-01-132~134）已在 routes.rs 挂载并限企业管理员（realm=customer + RBAC 132/133/134 + member_role=admin 双重校验，普通成员 403）；客户注册/邀请/审核、API-01-135/136 续费、API-01-141 对客报价列表、API-15-028 原单资料列表仍未挂载或顺延。',
    handling: '员工后台 11 页全功能；访客 12 页在 admin-web 提供逐编号规格/真实快照与草稿核对（公开 SSR 归 Nuxt 前台）；UI-01-25 企业管理员会话接真实 /portal/members 与编辑/停用（普通成员显示非管理员只读说明、不渲染成员表与管理按钮，员工预览只读）；续费/邀请/下载分组/报价列表未开放项保持禁用说明。UI-02-13 保持只读视图不代客确认。',
  },
  {
    code: 'B2-FE-G05',
    level: '契约缺口',
    title: '预览凭据签发、素材标签/版权/替换/回收与组件/模板/模型写接口未挂载',
    uiCodes: ['UI-01-17', 'UI-01-18', 'UI-01-19'],
    formalRef: 'PRODUCT DIFF-D-05 / TBD-15、TECH §14.5',
    evidence: 'POST /staff/media（API-01-017）已挂载；仍未挂载 API-01-014 预览凭据、cms-component/cms-template/cms-model 写路由、素材标签/版权/替换与回收恢复（API-01-068/069）。',
    handling: '素材页支持真实文件上传（SHA-256）→ 一键/直接登记到 cms_media（API-01-017）与受控下载、引用明细查询；标签/版权/替换/回收按钮保持禁用并注明 TBD-15。装修页外部预览凭据链接按钮禁用说明，保留本地安全画布与已发布快照预览。',
  },
  {
    code: 'B2-FE-G06',
    level: '文档差异',
    title: '内容版本扩展字段未落独立列，发布批次不生成内容路由项',
    uiCodes: ['UI-01-18', 'UI-01-24'],
    formalRef: 'PRODUCT DIFF-D-06 / TBD-16；API-01-016 / API-01-022',
    evidence: 'cms.rs create_content_version INSERT 仅写 (content_id, revision, title, body, author_id, status, ...)，不写 site_id、price_mode、public_price、case_permission、anonymized、seo 独立列；create_release 中 content_ids 查询 cms_content_version.id 更新状态但不写 cms_release_item。',
    handling: '前端将价格模式、公开价（十进制文本）、匿名脱敏确认放入 body.fields 保存并回读 body；公开价非十进制客户端拦截；内部成本/底价无输入框。发布确认弹窗明示「服务端仅切内容版本状态，不生成 cms_release_item 路由」。',
  },
  {
    code: 'B2-FE-G07',
    level: '顺延项',
    title: '营销弹窗新建接口未挂载（仅启停可用）与获客统计报表属 B6',
    uiCodes: ['UI-01-21'],
    formalRef: 'TECH §14.3/§14.5；模块 14 B6',
    evidence: '推广活动创建（API-01-019）、渠道费用登记（API-01-020）、弹窗启停（sm0118-1-a01/a02）与 SEO 写/巡检已挂载；routes.rs 无 cms_prompt 新建 POST；模块 14 获客成本报表 API-14-003 属 B6。',
    handling: '活动/费用创建与弹窗启停已放开（弹窗列表仅对已有 cms_prompt 行启停，不伪造新建弹窗按钮）；PV/UV 与获客成本趋势继续显示「统计服务未开放（B6）」，不伪造 0 元获客成本。',
  },
  {
    code: 'B2-FE-G09',
    level: '契约缺口',
    title: '权限目录投影与 handler 鉴权动作不一致（me_view 只遍历 B1_PERMISSIONS）',
    uiCodes: ['全部 B2 页面'],
    formalRef: 'PRODUCT DIFF-B1-07、TBD-19/20；TECH §14.3 权限说明',
    evidence: 'service.rs me_view 仅遍历 B1_PERMISSIONS；目录未收录 目录已新增 portal API-01-132/133/134；其余 P2 动作码、客户五维尾码、SEO 尾码、坐席尾码及 crm_route_rule 等 config action，亦缺 crm_lead:sm0201-1-a02 等既有动作与 crm_opportunity:quote（目录写 crm_quote:create，handler 校验 crm_opportunity:quote）。',
    handling: 'me.permissions 显式目录点匹配为 exact（如 crmMerge.submit、demo.create）；目录盲区动作绑定声明的同域目录权限点 proxy（配置 all_authorized 写用 sales 被 deny 的 API-02-003 裁剪），服务端一旦 403 立即写内存拒绝集合隐藏/锁定该动作绝不重发。直输无权限 URL 由路由守卫到 /403 且零业务请求。',
  },
  {
    code: 'B2-FE-G10',
    level: '文档差异',
    title: '部分状态机尾码与正式矩阵存在差异（含审批/复检边保护）',
    uiCodes: ['UI-01-16', 'UI-01-20', 'UI-01-22', 'UI-02-02', 'UI-02-10', 'UI-02-12'],
    formalRef: '状态机矩阵 SM0103-1/SM0116-1/SM0119-1/SM0122-1/SM0205-1/SM0223-1/SM0228-1',
    evidence: '表单启停均 a01（draft/disabled→active，无 a02）；咨询判无效 pending/failed 均 a04（无 a05）；商机 paused 输单用 a06（无 a07）且 lost→open(a03) 未实现；报价支持 a01/a02/a09/a10（a11 与 a04 未实现）；a03(pending→active) 经 328fef7 已强制校验一次性审批单 wf_instance（缺审批依据返回 422 02_078_APPROVAL），B2 无审批创建接口故前端保持禁用；SEO 问题经 484013b 已禁止人工 a01（422 01_078_STATE），重开为 a03(fixed)/a04 或 a03(ignored)；巡检自动把范围内消失 open 问题置 fixed（ignored 不自动关闭）；SM0205-1 left 终态无复职边。',
    handling: '按钮严格按后端真实边与正式权限边界构造：未实现边禁用说明；quote pending→active a03 不开放绕过审批按钮（后端现强制校验真实审批单 wf_instance，无依据 422 02_078_APPROVAL，且 B2 无审批创建接口）；SEO 问题不提供人工「标已修复」（a01 留系统复检），仅放开运营忽略 a02 与重开 a03；所有写请求统一带 If-Match 真实行版本与幂等键、CSRF。',
  },
  {
    code: 'B2-FE-G11',
    level: '契约缺口',
    title: '模块 13 待办接口参数/返回与 PRODUCT 第 8 章差异',
    uiCodes: ['UI-13-01', 'UI-13-03', 'UI-02-01'],
    formalRef: 'PRODUCT §8.2/§8.3 TD-01~10、API-13-001/003/004',
    evidence: 'handlers/b2.rs TodoQuery 仅有 status、limit（未解析 scope/due/cursor）；list_todos SQL 固定 account_id=本人（scope=team 会返回本人数据）；todo_target 仅返回 {object_type, object_id, title} 且不检查 status=open；/staff/desk/overview（API-13-001）未挂载。计划完成/取消同步待办 done/void。',
    handling: '只请求本人 open 待办，团队 Tab 禁用绝不冒充团队；today/late/week 本地按 due_at 筛选；去办理前校验本地 open、调 API-13-004 后按白名单映射站内路由并复核仍 open；403/404 失权立即清空摘要并写内存锁禁止重发；卡片非授权/未开放指标显示「—」。',
  },
  {
    code: 'B2-FE-G12',
    level: '文档差异',
    title: '通用记录列表无服务端筛选分页参数，部分 PATCH DTO 字段窄',
    uiCodes: ['全部列表页'],
    formalRef: 'PRODUCT §3.2/§3.3 公共交互、API-02-030~033',
    evidence: 'records.rs RecordQuery 仅 limit（忽略 status/site_id 等业务 query）；PatchLead 仅 company/person/region；PatchCustomer 无 credit_code；PatchOpportunity 仅 name；所有写 DTO deny_unknown_fields（PatchContact 已支持 name/preferred/methods 全量替换）。',
    handling: '从服务端逐对象鉴权返回的 items 做前端筛选/排序/分页；编辑只提交 DTO 白名单内变更字段且空变更预拦截；联系渠道替换独立勾选且禁传掩码值，绝不把掩码字符串写回真实字段。',
  },
  {
    code: 'B2-FE-G13',
    level: '契约缺口',
    title: '客户回收站恢复、意向产品手工写、商机日常转交与标签写接口未挂载',
    uiCodes: ['UI-02-05', 'UI-02-07', 'UI-02-10'],
    formalRef: 'PRODUCT TBD-25/30、G30；TECH §14.5',
    evidence: '客户合并 merge-requests（API-02-010）、crm-contact PATCH（API-02-032）、SM0205-1 离职、SM0217-1 协作撤销均已挂载且 review kind=merge 批准同事务执行 execute_customer_merge；G13/G20/G21 归属与 shared 读列表已在后端修复。客户与线索数据范围最终口径（484013b B2-D-21）：pending 待分配线索不共享、仅 all_authorized 可见，入池 pool 后公海线索对销售只读共享且默认掩码。仍未挂载客户回收站恢复（deleted_at 清除）、crm_opp_product 手工写、商机日常 transfer、标签增删（API-02-140）。',
    handling: '客户合并走真实申请→非申请人主管裁定通过→同事务迁移回读；联系人修改/离职/协作撤销已放开；回收站查看只读并注明恢复接口未挂载，意向产品手工写/商机日常转交/标签写保持禁用说明。',
  },
  {
    code: 'B2-FE-G14',
    level: '顺延项',
    title: '文件/导出 P0-3 A 版最小能力与配额说明（PDF/Excel 与 OSS 直传顺延）',
    uiCodes: ['UI-01-19', 'UI-02-02', 'UI-02-05', 'UI-02-12'],
    formalRef: 'TECH §12.2/§14.5',
    evidence: 'upload_complete 为 base64 + sha256 摘要核验落 sys_file_blob（private）；download_file 每次鉴权返回非 JSON 文件流；export_records 仅支持 crm-lead/crm-customer/crm-opportunity/crm-quote 四类 CSV。sys-file/sys-upload 不在 records.rs map_resource 中。',
    handling: '上传用 crypto.subtle 计算 SHA-256 + base64 走真实接口，随后可登记 cms_media；下载用原生 fetch credentials:include 读 Blob；导出不提供 PDF/Excel 按钮（顺延 B6），不宣称 OSS 直传。',
  },
  {
    code: 'B2-FE-G15',
    level: '顺延项',
    title: '定时发布调度与客户自助注册/邀请审核顺延',
    uiCodes: ['UI-01-24', 'UI-01-13', 'UI-01-25'],
    formalRef: 'TECH §14.5、§13.5',
    evidence: 'create_release INSERT 未写 scheduled_at 且立即置 active，publish_scheduled 为空实现；客户注册/邀请/审核属模块 09（TECH §14.5），routes.rs 未提供邀请 POST（仅 /portal/members 查询/编辑/停用）。',
    handling: '发布页定时发布时间选择器禁用并说明服务端当前仅即时生效；UI-01-25 保持「邀请企业成员」禁用说明（邀请链路顺延模块 09），不伪造邀请成功。',
  },
]

export function gapsForUi(uiCode: string): ContractGapItem[] {
  const isVisitorSpec = /^UI-01-(0[1-9]|1[0-2])$/.test(uiCode)
  return CONTRACT_GAPS.filter((g) => {
    if (g.uiCodes.includes(uiCode)) return true
    if (g.uiCodes.includes('全部 B2 页面') && !isVisitorSpec) return true
    if (g.uiCodes.includes('全部列表页') && !isVisitorSpec && uiCode.startsWith('UI-02-')) return true
    return false
  })
}

// ---------------- 访客 12 页规格（用于后台规格/快照核对视图差异化渲染） ----------------

export interface VisitorPageSpec {
  uiCode: string
  title: string
  subtitle: string
  defaultPath: string
  pageKind: string
  theme: string
  nav: string[]
  heroTitle: string
  heroSubtitle: string
  sections: Array<{ heading: string; items: string[] }>
  checks: string[]
  apis: Array<{ code: string; label: string; state: 'backend-ready' | 'nuxt-task' | 'deferred'; note: string }>
  staffLinks: Array<{ label: string; path: string }>
  feature: 'home' | 'products' | 'productDetail' | 'cases' | 'caseDetail' | 'news' | 'article' | 'campaign' | 'search' | 'form' | 'chat' | 'statusPage'
}

export const VISITOR_PAGE_SPECS: Record<string, VisitorPageSpec> = {
  'UI-01-01': {
    uiCode: 'UI-01-01',
    title: '品牌首页',
    subtitle: '深蓝科技默认主题 · 首屏主视觉唯一 h1 · 多级导航键盘可达 · 预约演示带本站上下文',
    defaultPath: '/',
    pageKind: 'home',
    theme: '深蓝科技',
    nav: ['首页', '产品中心', '行业方案与案例', '新闻动态', '关于我们'],
    heroTitle: '以可信软件与技术服务驱动企业数字化',
    heroSubtitle: '只读取已核准域名对应站点的当前生效发布快照（cms_site.published_id）',
    sections: [
      { heading: '首屏行动区', items: ['预约演示按钮携带本站 site 上下文进入 UI-01-10', '核心文案立即可见，不依赖动画结束解锁按钮', '客户登录入口常显'] },
      { heading: '已发布区块渲染原则', items: ['只渲染生效快照内 blocks，空区块不渲染空骨架', '导航来自启用栏目与已上线页面快照', '访问事件上报失败不阻断正文阅读'] },
    ],
    checks: ['首屏仅一组主视觉与唯一 h1', '多级下拉支持键盘展开与 Esc 收起', '未发布/未核验域名不回落其他站点', 'prefers-reduced-motion 下静态呈现'],
    apis: [
      { code: 'API-01-001', label: 'GET /internal/site/render', state: 'backend-ready', note: '已挂载，返回已发布快照' },
      { code: 'API-01-005/025', label: '访问事件与访客 Cookie', state: 'nuxt-task', note: '公开访问侧上报接口未在 B2 后台 routes 挂载，由前台任务核对' },
    ],
    staffLinks: [
      { label: '装修首页版本', path: '/cms/decorations' },
      { label: '发布与恢复', path: '/cms/releases' },
    ],
    feature: 'home',
  },
  'UI-01-02': {
    uiCode: 'UI-01-02',
    title: '产品目录与版本对比',
    subtitle: '左侧分类 + 产品卡 · 仅公开版本可勾选对比 · 价格模式四态 · 禁展示成本/底价/成交价',
    defaultPath: '/products',
    pageKind: 'list',
    theme: '深蓝科技',
    nav: ['产品目录', '版本对比表', '预约方案咨询'],
    heroTitle: '产品中心与商业版本',
    heroSubtitle: '价格模式：公开定价 / 起售价展示对外价；面议 / 隐藏展示「咨询获取方案」',
    sections: [
      { heading: '对比交互', items: ['仅已公开版本加入对比，对比表首列固定', '下架或跨站失效条目自动移除并提示', 'H5 分类横向滑动'] },
      { heading: '价格红线', items: ['无公开价一律显示咨询入口', '绝不出现内部成本、底价、成交价', '有效产品引用取最小 pr_product 只读目录（种子）'] },
    ],
    checks: ['四种 price_mode 文案互不错位', '对比表首列固定且移动端内部横滚', '无公开产品时空态给企业介绍与咨询入口'],
    apis: [
      { code: 'API-01-001', label: '已发布产品页快照', state: 'backend-ready', note: '读取发布批次中的产品页与内容' },
      { code: 'GET /records/pr-product', label: '最小产品只读目录', state: 'backend-ready', note: 'P0-3 种子产品可用于结构核对（不代表完整产品中心发布）' },
    ],
    staffLinks: [{ label: '内容与产品文案编排', path: '/cms/contents' }],
    feature: 'products',
  },
  'UI-01-03': {
    uiCode: 'UI-01-03',
    title: '软件产品详情',
    subtitle: '首屏预览 + 锚点目录 + 能力套餐 + 静音视频封面兜底 + 预约带入意向产品',
    defaultPath: '/products/detail',
    pageKind: 'detail',
    theme: '深蓝科技',
    nav: ['产品概览', '核心能力', '版本套餐', '客户案例', '常见问题'],
    heroTitle: '软件产品能力全景与版本套餐',
    heroSubtitle: '切换版本保留阅读锚点；URL product_id 仅作预选，提交仍由服务端校验',
    sections: [
      { heading: '页面结构', items: ['首屏视频默认静音，加载失败展示封面与替代文本', '套餐对比仅展示对客权益与价格模式', '关联方案与案例跨站未授权不渲染死链'] },
      { heading: '预约与素材', items: ['点预约进入本站 UI-01-10 并预选意向产品', '截图含客户内部数据须已脱敏方可公开', '下架版本不显示报价/购买误导按钮'] },
    ],
    checks: ['锚点切换保留位置', '关联下架卡片不出现死链', '截图 ALT 完整'],
    apis: [{ code: 'API-01-001/003', label: '快照 + 公开表单定义', state: 'backend-ready', note: '公开表单读取已挂载' }],
    staffLinks: [{ label: '内容版本编制', path: '/cms/contents' }],
    feature: 'productDetail',
  },
  'UI-01-04': {
    uiCode: 'UI-01-04',
    title: '行业方案与案例库',
    subtitle: '行业/场景标签筛选 · 16:9 图文卡 · 案例匿名化去实名 · 返回保留筛选与滚动',
    defaultPath: '/solutions',
    pageKind: 'list',
    theme: '深蓝科技',
    nav: ['全部行业', '智能制造', '现代服务', '软件与科技'],
    heroTitle: '行业数字化方案与客户实践',
    heroSubtitle: '仅本站已发布且公开、授权有效的案例；anonymized=true 隐藏客户实名',
    sections: [
      { heading: '筛选与游标', items: ['选中标签即刷新公开列表并重置分页游标', 'URL 同步规范筛选参数便于分享', '返回列表恢复筛选与滚动位置'] },
      { heading: '授权与匿名', items: ['未授权公开案例不显示客户名与 Logo', '匿名案例不渲染信用代码与项目内部代号', '零命中显示「重置筛选」'] },
    ],
    checks: ['匿名模式不输出真实客户名', '无命中空态可一键重置', '跨站未授权案例不出现'],
    apis: [{ code: 'API-01-001', label: '本站已发布案例快照', state: 'backend-ready', note: '由发布快照驱动' }],
    staffLinks: [{ label: '案例内容与授权编制', path: '/cms/contents' }],
    feature: 'cases',
  },
  'UI-01-05': {
    uiCode: 'UI-01-05',
    title: '方案与案例详情',
    subtitle: '背景目标 → 实施方案 → 成效数字 → 关联产品 · 授权撤回即时不可见',
    defaultPath: '/cases/detail',
    pageKind: 'detail',
    theme: '深蓝科技',
    nav: ['背景与目标', '实施方案', '项目成效', '关联产品'],
    heroTitle: '方案与案例实施详情',
    heroSubtitle: '案例公开授权到期或客户要求下架后，公开页立即返回状态页/404',
    sections: [
      { heading: '正文与关联', items: ['面包屑返回上级并保留来源筛选', '锚点跳转四个核心章节', '下架或跨站未授权关联项服务端渲染前剔除'] },
      { heading: '撤权优先', items: ['SM0108-1 归档或授权到期后不再公开', '缓存不可绕过实时撤权', '已撤权对象跳转 UI-01-12 / 404'] },
    ],
    checks: ['下架后不再返回 200 正文', '关联失效项无死链', '客户名按授权匿名设置展示'],
    apis: [{ code: 'API-01-001', label: '实时校验快照可见性', state: 'backend-ready', note: '公开渲染按站点与生效发布解析' }],
    staffLinks: [{ label: '内容主档归档/恢复', path: '/cms/contents' }],
    feature: 'caseDetail',
  },
  'UI-01-06': {
    uiCode: 'UI-01-06',
    title: '新闻动态与资料列表',
    subtitle: '多级启用栏目 · 置顶与推荐 · 真实 <a href> 分页链接 · 下载资料绑定指定表单',
    defaultPath: '/news',
    pageKind: 'list',
    theme: '深蓝科技',
    nav: ['企业新闻', '产品动态', '技术洞察', '资料下载'],
    heroTitle: '新闻动态与资料中心',
    heroSubtitle: '仅展示已到发布时间的已发布公开内容；canonical 随栏目更新',
    sections: [
      { heading: '列表与 SEO', items: ['真实 <a href> 分页链接供爬虫抓取', '封面图 ALT 完整、时间按 Asia/Shanghai', '草稿、未到定时发布、过期内容不出现'] },
      { heading: '资料下载门槛', items: ['绑定指定表单的资料先进入表单提交', '提交成功后发受控下载凭证', '不暴露私有文件永久公网地址'] },
    ],
    checks: ['分页为真实链接而非仅 JS 按钮', '私密/内部资料不在列表出现', '栏目切换更新 canonical'],
    apis: [{ code: 'API-01-001/003', label: '快照 + 绑定表单定义', state: 'backend-ready', note: '公开表单与发布快照接口已挂载' }],
    staffLinks: [{ label: '新闻内容编排', path: '/cms/contents' }, { label: '表单配置', path: '/cms/forms' }],
    feature: 'news',
  },
  'UI-01-07': {
    uiCode: 'UI-01-07',
    title: '文章及企业介绍单页',
    subtitle: '正文最大 760px、行高 ≥1.6 · 侧边目录高亮 · audience 分级访问 · 防 XSS',
    defaultPath: '/about',
    pageKind: 'page',
    theme: '极简白色',
    nav: ['文章正文', '阅读目录', '相关企业介绍'],
    heroTitle: '文章与企业介绍单页',
    heroSubtitle: '只渲染 published 快照正文；登录后/指定对象内容须服务端鉴权通过',
    sections: [
      { heading: '阅读体验', items: ['h1 唯一，正文行高 ≥1.6、最大宽 760px', '侧边目录随滚动高亮当前章节', '配图 ALT 完整（缺失列入 SEO 巡检）'] },
      { heading: '访问与清洗', items: ['audience=public 匿名可读', 'audience 登录/指定对象：匿名引导登录，登录后无权返回 403 且不泄露摘要', '禁 <script>、on* 事件属性与 javascript: 协议'] },
    ],
    checks: ['正文无脚本执行', '受限内容匿名不泄露摘要', '正文宽度与对比度合规'],
    apis: [{ code: 'API-01-001', label: '单页快照读取', state: 'backend-ready', note: '公开快照接口；audience 细粒度前台拦截在 Nuxt 任务核验' }],
    staffLinks: [{ label: '单页装修与 SEO', path: '/cms/decorations' }],
    feature: 'article',
  },
  'UI-01-08': {
    uiCode: 'UI-01-08',
    title: '推广落地页',
    subtitle: '活动首屏 + 卖点 + 限时说明 + 嵌入表单 · SM0117-1 派生窗口外停止收集',
    defaultPath: '/campaign/spring',
    pageKind: 'landing',
    theme: '蓝紫渐变',
    nav: ['活动权益', '限时政策', '立即预约'],
    heroTitle: '限时专属数字化转型方案',
    heroSubtitle: '首次进入保留首次渠道归因与 campaign_id，过滤伪造归属参数',
    sections: [
      { heading: '活动窗口派生', items: ['planned 未开始：展示预告，不开放提交', 'active 投放期：渲染嵌入表单与倒计时说明', 'ended 已结束或页面下架：关闭表单并展示常规联系入口'] },
      { heading: '归因与适配', items: ['首次来源 attribution 只记录合法推广参数', 'H5 底部固定行动按钮避开安全区', '活动结束历史咨询归因保留不删改'] },
    ],
    checks: ['非投放期不渲染可提交表单', '截止时间按业务时区展示', 'H5 底部按钮不遮挡内容'],
    apis: [{ code: 'API-01-001/003/004/019', label: '快照 + 表单读取/提交 + 活动配置', state: 'backend-ready', note: '窗口派生由 starts_at/ends_at 计算；cms_campaign 创建已挂载（API-01-019）' }],
    staffLinks: [{ label: '渠道推广台账', path: '/cms/campaigns' }, { label: '落地页装修', path: '/cms/decorations' }],
    feature: 'campaign',
  },
  'UI-01-09': {
    uiCode: 'UI-01-09',
    title: '站内搜索',
    subtitle: '仅检索当前域名已发布公开内容 · 默认 20 条分页 · 防 XSS 回显 · 零结果换词建议',
    defaultPath: '/search',
    pageKind: 'search',
    theme: '极简白色',
    nav: ['全部结果', '产品', '文章', '案例'],
    heroTitle: '站内公开内容检索核对',
    heroSubtitle: '撤权、过期、草稿、客户中心私密页均不得进入公开搜索结果',
    sections: [
      { heading: '检索边界', items: ['只按当前核准站点过滤已发布公开快照项', '关键词为空或超长前端提示不提交非法请求', '点击结果前目标页仍再次服务端鉴权'] },
      { heading: '空态与转义', items: ['零结果显示换词建议与热门产品/联系入口', '搜索词高亮仅做文本分段渲染，不使用 innerHTML', '提交新关键词重置分页游标'] },
    ],
    checks: ['私密内容零命中', 'XSS 关键词仅作文本显示', '检索接口缺口如实提示而非伪造全站索引'],
    apis: [
      { code: 'API-01-002', label: '公开站内搜索 API（前台链路）', state: 'nuxt-task', note: '公开搜索已在后端挂载并过滤受限 audience（B2-D-14），按派工搜索展示由 Nuxt 前台任务负责、本后台不改前台检索；此处仅做本地快照文本核对' },
    ],
    staffLinks: [{ label: 'SEO 与收录检查', path: '/cms/seo' }],
    feature: 'search',
  },
  'UI-01-10': {
    uiCode: 'UI-01-10',
    title: '咨询与演示预约',
    subtitle: '服务端发布版字段驱动 · consent 必选 · 锁定 revision + 幂等键 · 只返回公开回执',
    defaultPath: '/contact',
    pageKind: 'form',
    theme: '深蓝科技',
    nav: ['预约演示', '隐私与授权说明'],
    heroTitle: '预约产品演示与方案咨询',
    heroSubtitle: '以下沙盒直接读取真实已启用表单（API-01-003）并调用真实提交接口（API-01-004）',
    sections: [
      { heading: '真实提交约束', items: ['revision 与 If-Match 均传当前表单 revision（submit_form 按 revision 校验 If-Match）', '提交中锁定按钮与幂等键，重复点击不并发多发', 'consent 必须为 true，验证码开启时须 challenge 非空'] },
      { heading: '回执安全红线', items: ['只展示公开 receipt 与 message，绝不显示命中已有客户/负责人/原报价', '试用申请提示「已受理，非试用开通」', '409 01_004_REVISION 提示表单升级并重读新版本、保留非敏感输入'] },
    ],
    checks: ['停用/非 active 站点表单拒绝提交', '手机号/邮箱格式按 rules 校验并聚焦首错', '原始提交落库与 CRM 交接状态可在 UI-01-20 回查'],
    apis: [
      { code: 'API-01-003', label: 'GET /public/forms/{id}', state: 'backend-ready', note: '已挂载并校验 Host 命中本站 verified 域名（TECH §13.1）；沙盒经本地 Vite 代理按本站 verified 域名转发 Host/Origin' },
      { code: 'API-01-004', label: 'POST /public/forms/{id}/submissions', state: 'backend-ready', note: '已挂载，要求同源 Origin 且站点 active 且已发布；缺联系方式按 B2-D-15 留存 failed 并返回 200 回执' },
      { code: 'API-01-026~028', label: '访客附件上传核验（前台链路）', state: 'nuxt-task', note: '接口已在后端挂载（A 版 base64 受控附件）；访客附件上传组件归 Nuxt 前台任务，后台沙盒不收附件、不伪造附件 URL' },
    ],
    staffLinks: [{ label: '表单设计与启停', path: '/cms/forms' }, { label: '原始咨询记录', path: '/cms/forms?tab=submissions' }],
    feature: 'form',
  },
  'UI-01-11': {
    uiCode: 'UI-01-11',
    title: '在线客服与人工咨询',
    subtitle: 'B2 人工/留言降级模式 · AI 接口属模块 12（B5）未启用 · 不显示伪造机器人气泡',
    defaultPath: '/support',
    pageKind: 'page',
    theme: '极简白色',
    nav: ['人工在线咨询', '离线留言', '帮助与自助服务'],
    heroTitle: '人工咨询与离线留言服务',
    heroSubtitle: '当前服务模式：人工/留言降级（AI 自动应答未启用，TBD-04）',
    sections: [
      { heading: '人工会话规则', items: ['会话转人工后（routing/human）停止一切自动回复', '无坐席在线时引导有效联系方式留资并走表单同等 CRM 规则', '会话 closed 后发送被拒 409 01_007_CLOSED'] },
      { heading: '匿名安全边界（CT-02）', items: ['匿名咨询先独立留原始记录，不直接创建服务工单', '登录客户经企业与权限核验并确认后才可建工单（工单属模块 05 B3）', '客户端 client_id UUID 去重与失败保留正文重试在 Nuxt 前台实现'] },
    ],
    checks: ['页面不出现假 AI 回复气泡', '人工未接管时不冒充人工坐席', '匿名不直建工单'],
    apis: [
      { code: 'API-01-006~008/080~082/131/140', label: '会话创建/消息/坐席接管回复', state: 'nuxt-task', note: '公开会话与后台坐席接管/回复/正文接口均已挂载；公开访客聊天组件交互归 Nuxt 前台任务核验，后台坐席台已可用' },
      { code: 'API-12-013~027', label: 'AI 自动应答', state: 'deferred', note: '模块 12 B5 顺延，不接入外部模型' },
    ],
    staffLinks: [{ label: '客服坐席台（只读核对）', path: '/cms/chat-desk' }, { label: '留资表单', path: '/cms/forms' }],
    feature: 'chat',
  },
  'UI-01-12': {
    uiCode: 'UI-01-12',
    title: '维护及页面不可用',
    subtitle: '区分站点维护 / 页面下架调整 / 404 / 未登记域名 · 不向匿名泄露堆栈与内部批次号',
    defaultPath: '/maintenance',
    pageKind: 'not_found',
    theme: '深蓝科技',
    nav: ['返回首页', '联系支持'],
    heroTitle: '站点状态与不可用页面核对',
    heroSubtitle: '维护状态下关闭一切表单提交与预约写入，服务端同样拒绝',
    sections: [
      { heading: '状态语义', items: ['maintenance：展示公开联系方式与预计恢复说明，表单提交按钮一律隐藏', 'offline/recycled：提示页面已调整并给返回首页入口', '404：Nuxt 前台返回真实 HTTP 404，非 200 软 404'] },
      { heading: '域名安全', items: ['未登记域名直接拒绝，绝不回落默认站或其他站品牌', '不向匿名暴露 SQL、堆栈、内部路径或批次号', '公开联系电话按字段权限与公开策略核对后展示'] },
    ],
    checks: ['维护态无提交按钮', '404 语义明确', '未登记域名不泄露任何站点信息'],
    apis: [{ code: 'API-01-001', label: '公开渲染拒绝/快照状态', state: 'backend-ready', note: '仅已核验域名且站点运行中返回快照；maintenance/draft/disabled 由公开渲染逻辑拒绝' }],
    staffLinks: [{ label: '站点启停与维护状态流转', path: '/cms/sites' }],
    feature: 'statusPage',
  },
}

export function getVisitorSpec(uiCode: string): VisitorPageSpec {
  return VISITOR_PAGE_SPECS[uiCode.toUpperCase()] || VISITOR_PAGE_SPECS['UI-01-01']
}

// ---------------- 表单选项常量（对齐 TECH §12.4 与服务端校验） ----------------

export const PAGE_KIND_OPTIONS = [
  { value: 'home', label: '首页（home，全站仅一个生效首页）' },
  { value: 'page', label: '普通单页（page）' },
  { value: 'list', label: '列表页（list）' },
  { value: 'detail', label: '详情页（detail）' },
  { value: 'landing', label: '营销落地页（landing）' },
  { value: 'form', label: '表单页（form）' },
  { value: 'search', label: '搜索结果页（search）' },
  { value: 'login', label: '登录页（login，保留强制鉴权）' },
  { value: 'register', label: '注册页（register，保留强制鉴权）' },
  { value: 'not_found', label: '404 页（not_found）' },
  { value: 'portal_page', label: '客户中心业务页（portal_page，保留强制鉴权）' },
]

export const FORM_FIELD_TYPES = [
  { value: 'text', label: '单行文本' },
  { value: 'textarea', label: '多行文本' },
  { value: 'mobile', label: '手机号' },
  { value: 'phone', label: '固话/电话' },
  { value: 'email', label: '邮箱' },
  { value: 'select', label: '下拉单选' },
  { value: 'checkbox', label: '多选框' },
  { value: 'radio', label: '单选框' },
  { value: 'consent', label: '隐私同意' },
]

export const FORM_MAPPINGS = [
  { value: '', label: '不映射 CRM（仅留资）' },
  { value: 'person', label: 'person 姓名' },
  { value: 'phone', label: 'phone 电话' },
  { value: 'mobile', label: 'mobile 手机' },
  { value: 'email', label: 'email 邮箱' },
  { value: 'wechat', label: 'wechat 微信' },
  { value: 'company', label: 'company 企业' },
  { value: 'region', label: 'region 地区' },
  { value: 'industry', label: 'industry 行业' },
  { value: 'demand', label: 'demand 需求' },
  { value: 'product_ids', label: 'product_ids 意向产品' },
  { value: 'credit_code', label: 'credit_code 信用代码' },
]

export const FORM_KIND_OPTIONS = [
  { value: 'consult', label: '咨询留资（consult）' },
  { value: 'demo', label: '预约演示（demo）' },
  { value: 'trial', label: '试用申请（trial，回执不代表开通）' },
  { value: 'download', label: '资料下载申请（download）' },
]

export const CUSTOMER_KINDS = [
  { value: 'enterprise', label: '企业' },
  { value: 'individual', label: '个人' },
  { value: 'government', label: '政府/事业单位' },
  { value: 'other', label: '其他' },
]

export const CONTACT_ROLES = [
  { value: 'decision_maker', label: '最终决策人' },
  { value: 'purchase', label: '采购/商务' },
  { value: 'user', label: '实际使用人' },
  { value: 'finance', label: '财务负责人' },
  { value: 'technical', label: '技术负责人' },
  { value: 'primary', label: '主联系人' },
  { value: 'other', label: '其他' },
]

export const CONTACT_METHOD_KINDS = [
  { value: 'mobile', label: '手机' },
  { value: 'phone', label: '电话' },
  { value: 'landline', label: '固话' },
  { value: 'wechat', label: '微信' },
  { value: 'email', label: '邮箱' },
  { value: 'other', label: '其他渠道' },
]

export const FOLLOW_METHODS = [
  { value: 'phone', label: '电话外呼（phone）' },
  { value: 'mobile', label: '手机外呼（mobile）' },
  { value: 'landline', label: '固话（landline）' },
  { value: 'wechat', label: '微信沟通（wechat）' },
  { value: 'email', label: '邮件（email）' },
  { value: 'visit', label: '客户拜访（visit）' },
  { value: 'onsite', label: '现场服务（onsite）' },
  { value: 'meeting', label: '线上会议（meeting）' },
  { value: 'demo', label: '产品演示（demo）' },
  { value: 'note', label: '内部备注（note，不计尝试/有效）' },
]

export const FOLLOW_OUTCOMES = [
  '有意向',
  '客户回复有效',
  '待考虑',
  '未接通',
  '拒绝',
  '已拜访',
  '已发送未回复',
  '内部备注',
]

export const INVALID_LEAD_REASONS = ['虚假信息', '重复线索', '无真实需求', '无法取得联系', '非目标行业或客户']

export const LOSS_REASONS = [
  '预算不足',
  '功能不符',
  '报价过高',
  '竞争对手成交',
  '客户自行开发',
  '项目取消或延期',
  '客户失联',
  '交付周期不符',
  '商务条款未达成',
  '其他原因',
]

export const OPP_KIND_OPTIONS = [
  { value: 'new_purchase', label: '新购（new_purchase）' },
  { value: 'upsell', label: '增购（upsell）' },
  { value: 'custom_dev', label: '定制开发（custom_dev）' },
  { value: 'api_service', label: '接口服务（api_service）' },
  { value: 'renewal', label: '续费（renewal）' },
]

export const PRICE_MODE_OPTIONS = [
  { value: 'public', label: '公开定价（展示对外公开价）' },
  { value: 'starting', label: '起售价（展示起售价）' },
  { value: 'negotiable', label: '面议（展示咨询获取方案）' },
  { value: 'hidden', label: '隐藏（不展示价格）' },
]

export const QUOTE_CHANNELS = [
  { value: 'portal', label: '客户中心（portal）' },
  { value: 'wechat', label: '微信通知（wechat）' },
  { value: 'email', label: '邮件（email）' },
  { value: 'sms', label: '短信（sms）' },
  { value: 'link', label: '受控链接（link）' },
]

export const SITE_THEMES = [
  { name: '深蓝科技', bg: '#08162F', title: '#F5FAFF', text: '#B6C8E2', accent: '#54E3ED', dark: true },
  { name: '极简白色', bg: '#FFFFFF', title: '#17253D', text: '#3D4C63', accent: '#1553C7', dark: false },
  { name: '黑色未来', bg: '#0B0D10', title: '#FFFFFF', text: '#B8C0CC', accent: '#ACF887', dark: true },
  { name: '蓝紫渐变', bg: '#18163B', title: '#FFFFFF', text: '#D9CCFF', accent: '#9EB8FF', dark: true },
  { name: '商务稳重', bg: '#F4F7FA', title: '#1B304B', text: '#334E68', accent: '#174A80', dark: false },
  { name: '创意动态', bg: '#171326', title: '#FFFFFF', text: '#D9CCE8', accent: '#FFB68D', dark: true },
]

export interface DecorComponentDef {
  component: string
  label: string
  description: string
  defaultProps: Record<string, string>
}

/** 属性键严禁 on* 开头（服务端 scan_no_script 会拒绝）。 */
export const DECOR_COMPONENTS: DecorComponentDef[] = [
  { component: 'hero', label: '首屏主视觉', description: '标题、副标题与主行动按钮', defaultProps: { title: '企业数字化软件与技术服务', subtitle: '可信交付 · 持续运营 · 清晰价格', buttonText: '预约演示', link: '/contact', align: 'left' } },
  { component: 'rich', label: '富文本区块', description: '纯文本段落展示（禁脚本）', defaultProps: { title: '核心能力', text: '面向软件与技术服务企业的一体化经营管理平台，覆盖获客、报价、交付与财务对账。' } },
  { component: 'product_list', label: '产品列表', description: '按公开产品目录展示卡片', defaultProps: { title: '产品中心', productIds: '', limitText: '3', priceNote: '标准版 / 面议咨询' } },
  { component: 'case_list', label: '客户案例', description: '已授权公开案例卡片', defaultProps: { title: '客户实践', anonymousText: '已开启匿名保护时隐藏客户实名', limitText: '3' } },
  { component: 'form_block', label: '表单嵌入', description: '引用本站已启用表单 ID', defaultProps: { title: '预约咨询', formId: '', submitText: '提交预约' } },
  { component: 'footer', label: '页脚信息', description: '公开联系方式与备案信息', defaultProps: { company: '企业名称', phoneText: '公开服务热线（仅公开联系方式）', copyrightText: '© 2026 版权所有' } },
]

export function createDefaultBlock(component: string): RowBlock {
  const def = DECOR_COMPONENTS.find((d) => d.component === component) || DECOR_COMPONENTS[0]
  return {
    component: def.component,
    revision: 1,
    props: { ...def.defaultProps },
  }
}

export interface RowBlock {
  component: string
  revision: number
  props: Record<string, string>
  terminal?: string
  locked?: boolean
}

export function normalizeBlock(raw: unknown): RowBlock | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const r = raw as Record<string, unknown>
  // G02 正式契约对齐（TECH §13.3）：render_page 公开快照输出 code/revision/props；后台草稿 layout 使用 component 键，二者均兼容
  const component = typeof r.component === 'string' ? r.component : typeof r.code === 'string' ? r.code : ''
  if (!component) return null
  const propsRaw = r.props && typeof r.props === 'object' && !Array.isArray(r.props) ? (r.props as Record<string, unknown>) : {}
  const props: Record<string, string> = {}
  for (const [k, v] of Object.entries(propsRaw)) {
    if (k.toLowerCase().startsWith('on') && k.length > 2) continue
    props[k] = typeof v === 'string' ? v : v === null || v === undefined ? '' : JSON.stringify(v)
  }
  return {
    component,
    revision: typeof r.revision === 'number' ? r.revision : 1,
    props,
  }
}

export interface FormFieldDraft {
  key: string
  label: string
  type: string
  required: boolean
  mapping?: string
  options?: string[]
}

export function validateFormDesign(input: {
  code: string
  title: string
  fields: FormFieldDraft[]
  redirect?: string
  limit: number
  windowSeconds: number
}): string | null {
  const code = input.code.trim()
  const title = input.title.trim()
  if (!code || code.length > 48) return '表单编码必填且不超过 48 字符（契约上限 48，DB 64）。'
  if (!title || title.length > 120) return '表单名称必填且不超过 120 字符（契约上限 120，DB 160）。'
  if (!input.fields.length || input.fields.length > 80) return '字段数量需在 1~80 之间。'
  const keys = new Set<string>()
  for (const f of input.fields) {
    const k = f.key.trim()
    if (!k || k.length > 64 || !/^[a-zA-Z][a-zA-Z0-9_]*$/.test(k)) return `字段 key「${k}」须以字母开头且仅含字母数字下划线、≤64 字符。`
    if (keys.has(k)) return `字段 key「${k}」重复，同一版本内必须唯一。`
    keys.add(k)
    if (f.mapping) {
      const allowed = FORM_MAPPINGS.map((m) => m.value).filter(Boolean)
      if (!allowed.includes(f.mapping)) return `字段 ${k} 的 CRM 映射 ${f.mapping} 不在服务端白名单内。`
    }
    if (containsUnsafeMarkup(f.label)) return `字段 ${k} 的显示名称含脚本或危险协议。`
  }
  if (input.redirect && input.redirect.trim() && !isSafeInternalRedirect(input.redirect)) {
    return '提交后跳转 redirect 仅允许以单个 / 开头的本站相对路径（禁止 // 或外链）。'
  }
  if (!Number.isInteger(input.limit) || input.limit < 0 || !Number.isInteger(input.windowSeconds) || input.windowSeconds < 1) {
    return '频率限制 limit 须为非负整数，窗口秒数 window_seconds 须为正整数。'
  }
  return null
}

export const STANDARD_STAGE_REFERENCE = [
  { name: '初步沟通', sort: 1, probability: '0.1', outcome: 'open' },
  { name: '需求确认', sort: 2, probability: '0.2', outcome: 'open' },
  { name: '产品演示', sort: 3, probability: '0.35', outcome: 'open' },
  { name: '方案制定', sort: 4, probability: '0.45', outcome: 'open' },
  { name: '正式报价', sort: 5, probability: '0.6', outcome: 'open' },
  { name: '商务谈判', sort: 6, probability: '0.75', outcome: 'open' },
  { name: '合同确认', sort: 7, probability: '0.9', outcome: 'open' },
  { name: '已成交（系统合同生效触发）', sort: 8, probability: '1', outcome: 'won' },
  { name: '已输单（必填输单原因）', sort: 9, probability: '0', outcome: 'lost' },
]

export const POOL_RULE_BASELINE = [
  { label: '新线索首次跟进时限', value: '24 小时（提前 2h 预警临期）' },
  { label: '已分配线索无有效跟进回收', value: '7 个自然日' },
  { label: '潜客无有效跟进回收', value: '30 个自然日' },
  { label: '长期未成交回收（可选）', value: '180 天；stale_days 为空时显示「未启用」而非 0' },
  { label: '日领取上限', value: '线索 20 条/日、客户 10 条/日，分别计数' },
  { label: '私海潜客持有上限', value: '300（池 holding_limit 可配置）' },
  { label: '原负责人重领冷却期', value: '7 天' },
  { label: '回收预警提前量', value: '长周期提前 3 天 / 1 天，首跟提前 2 小时' },
]

export function contrastRatioHex(hexA: string, hexB: string): number {
  const lum = (hex: string) => {
    const clean = hex.replace('#', '')
    if (clean.length !== 6) return 0
    const parts = [0, 2, 4].map((i) => {
      const c = parseInt(clean.slice(i, i + 2), 16) / 255
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
    })
    return 0.2126 * parts[0] + 0.7152 * parts[1] + 0.0722 * parts[2]
  }
  const l1 = lum(hexA)
  const l2 = lum(hexB)
  const hi = Math.max(l1, l2)
  const lo = Math.min(l1, l2)
  return (hi + 0.05) / (lo + 0.05)
}
