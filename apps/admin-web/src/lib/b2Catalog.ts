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
  visitorPage(9, '站内搜索', '本站已发布公开内容检索边界、分页重置与零结果建议核对（公开搜索 API-01-002 未挂载时如实标注）。'),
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
    summary: '域名申请绑定、主域/验证状态/证书/跳转展示；未挂载的主域切换、解绑与复验禁用说明。',
  },
  {
    uiCode: 'UI-01-16',
    name: '页面及导航管理',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/pages',
    perm: 'API-01-085',
    summary: '栏目只读树（PC/H5、顶/底位置与启停展示）与页面列表、新建建档、基础资料修改、版本与装修入口。',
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
    summary: 'cms_media 与引用明细只读台账、真实受控上传（SHA-256 摘要核验）与逐次鉴权下载；素材登记/版权/替换缺口说明。',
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
    summary: '推广活动、渠道费用、营销弹窗真实台账只读展示与窗口派生状态；活动/费用写接口未挂载禁用说明，报表区不伪造数据。',
  },
  {
    uiCode: 'UI-01-22',
    name: 'SEO规则与巡检',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/seo',
    perm: 'API-01-083',
    summary: 'SEO 三级优先级与模板变量预览、跳转/收录规则与问题真实只读列表；写接口未挂载禁用说明，无手工假修复按钮。',
  },
  {
    uiCode: 'UI-01-23',
    name: '客服坐席台',
    domain: '模块 01 官网管理',
    realmKind: 'staff',
    path: '/cms/chat-desk',
    perm: 'API-01-083',
    summary: '本站会话队列、真实聊天记录（失权 403 立即清空）、访客意向面板；未挂载接管/回复按钮禁用，AI 未启用提示与真实留资通道。',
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
    summary: '当前客户企业关系与成员只读核对；G07 成员邀请/编辑/停用接口未挂载禁用说明，屏蔽他企信息。',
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
    summary: '公海池新建/启停、默认规则参数展示、行锁防抢领取与并发 409 即时移除、冷却/名额提示；分配规则/成员配置未挂载只读展示。',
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
    summary: '多联系渠道掩码展示、角色与主联系人同事务切换提示、联系人不等于登录账号（G28）；渠道/离职/撤权无接口项禁用说明。',
  },
  {
    uiCode: 'UI-02-07',
    name: '归属与重复客户处理',
    domain: '模块 02 CRM 客户管理',
    realmKind: 'staff',
    path: '/crm/ownership',
    perm: 'API-02-079',
    anyPerms: ['API-02-079', 'API-02-060'],
    summary: '归属流水、主管直授协作与员工协作申请分开、归属申诉、保护期派生状态、转交客户、SM0216-1 裁定/拒绝/撤回及客户合并双栏预览。',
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
    summary: '真实流程版本与阶段树（概率 0..1 换算、outcome 结局与中间阶段区分）、标准参考阶段表；新建/启停接口未挂载禁用说明。',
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
    summary: '真实 crm_demo 日程（日/周/月与 7 态、改期 prior_id 新旧场次链、参与人只读）；预约/确认/改期等写接口按 TECH §12.7 顺延说明禁用。',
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
}

export const EXTRA_FORM_GAP: ContractGapItem = {
  code: 'B2-FE-G16',
  level: '文档差异',
  title: '表单专属产品/分配规则/通知人/起止时间未在 CreateForm DTO 中',
  uiCodes: ['UI-01-20', 'UI-01-10'],
  formalRef: 'PRODUCT DIFF-D-07 / TBD-17；API-01-018',
  evidence: 'models.rs CreateForm 仅收 code/title/kind/fields/guard/success_action（deny_unknown_fields）；服务端 cms.rs:1250 已从 success_action.to_crm 映射写入 cms_form.route_crm（基础转交 CRM 开关可用！）。',
  handling: '基础表单字段定义、mapping 白名单校验、guard 频率/窗口/验证码、success_action.message/to_crm/redirect 全部正常提交并验证 route_crm 映射；关联产品、专属分配规则 rule_id、通知目标 notify_targets、生效起止时间控件禁用并标明 TBD-17（启用动作仍走 sm0116-1-a01 状态机）。',
}

export const CONTACT_VALUE_MASK_GAP: ContractGapItem = {
  code: 'B2-FE-G17',
  level: '契约缺口',
  title: '通用记录接口对 crm_contact_method.value 与 crm_lead.landline 未默认掩码（字段脱敏缺口）',
  uiCodes: ['UI-02-06', 'UI-02-02', 'UI-02-05', '全部列表页'],
  formalRef: 'AGENTS §6 / 团队隔离要求、PRODUCT §4.4 字段权限与 DIFF-B1-06、B2-D-08',
  evidence: 'crates/core/src/authz.rs apply_field_modes_recursive 仅按 FIELD_SENSITIVE_EXACT/SUFFIX 键名或 methods[] 数组键触发掩码；crm_contact_method 平铺查询返回 {kind, value}，键名 value 不在敏感键集合，crm_lead.landline 固话列也不在名单内（后缀无 _landline），因此未配置 full 字段策略时仍原样输出明文。',
  handling: '前端 RecordField/maskSensitiveByDefault 对所有手机号/电话/固话/微信/邮箱字段及敏感渠道 value 强制本地默认掩码（已含 * 的服务端掩码原样保留；undefined 显示「无查看权限」）。建议 03 后续将 landline 加入敏感键并支持按行 kind 对 contact_method.value 应用 methods.value 策略；在 03 修复前前端不会把非掩码原值展示给用户。',
}

export const PORTAL_QUOTE_FIELDS_GAP: ContractGapItem = {
  code: 'B2-FE-G19',
  level: '文档差异',
  title: 'API-02-020 投递报价视图响应不含 status/confirmed_at/terms 字段',
  uiCodes: ['UI-02-13', 'UI-01-13'],
  formalRef: 'PRODUCT API-02-020 字段与 UI-02-13 页面说明',
  evidence: 'crates/crm/src/crm.rs portal_quote_view 返回 json!({code, revision, lines, total, valid_until, delivery_id})，未返回 status、confirmed_at、terms（且查询条件限定 current_flag=true 且 status 为 active/confirmed 且未过期）。',
  handling: '客户会话视图展示 code/revision/total/valid_until/lines 与投递凭据 presence，并明示当前可访问代表服务端判定为有效投递版本；客户点击重新读取用于确认前核验（若已确认仍返回 200 时视图无 confirmed_at 字段可回显），客户确认后的 confirmed_at 回执与员工侧 crm-quote 详情的 status=confirmed/confirmed_at 真实展示；旧版本被替代后访问返回 409 时隐藏报价单并显示失效提示。',
}

export const POOL_LIST_SCOPE_GAP: ContractGapItem = {
  code: 'B2-FE-G20',
  level: '契约缺口',
  title: '公海可领记录列表对 self_and_collab 销售返回空（pool_id 已落库但 owner_id=NULL）',
  uiCodes: ['UI-02-03'],
  formalRef: 'PRODUCT UI-02-03 公海领取列表与 §2.10 规则',
  evidence: '公海线索 assignment=pool、owner_id=NULL；iam_rule 对 sales 的 crm_lead:list 规则 scope_kind=self_and_collab，而 load_target 仅按 owner_employee_id 判定 is_self（owner_id=NULL 非本人），导致 GET /records/crm-lead 不把公海记录返回给销售。与此同时 POST /staff/pools/{id}/claims 校验 crm_pool:claim（all_authorized）后按 object_id 行锁领取可正常成功。',
  handling: '主管（all_authorized）在公海列表正常看到可领行并一键领取；对销售前端不伪造公海池内行数据，明示该数据范围缺口，并在公海领取区提供「按原单编号与版本号领取」兜底表单（同样走真实 pool.claim 权限守卫与 POST /pools/{id}/claims 行锁接口，绝不绕过权限或伪造列表）。建议 03 后续提供专用公海可领只读接口。',
}

export const STAGE_DICT_SCOPE_GAP: ContractGapItem = {
  code: 'B2-FE-G21',
  level: '契约缺口',
  title: '流程/阶段字典 crm_pipeline、crm_stage 在 self_and_collab 下对销售返回空列表',
  uiCodes: ['UI-02-09', 'UI-02-10', 'UI-02-04', 'UI-02-12'],
  formalRef: 'PRODUCT UI-02-09/10 销售流程与看板列、UI-02-04 转化建商机初始阶段选择',
  evidence: 'iam_rule 给 sales 的 crm_stage:*/crm_pipeline:* 规则 scope_kind=self_and_collab；而 service.rs load_target 的通用分支对 crm_pipeline/crm_stage 仅 SELECT EXISTS(id) 不设置 owner_employee_id/dept_id，scope_matches(SelfAndCollab) 恒 false，导致 GET /records/crm-stage 对销售返回 {items:[]}（主管 all_authorized 正常）。',
  handling: '前端如实提示该缺口，不伪造阶段名称；当阶段字典列表为空时看板用当前可见商机 stage_id 合成泳道列避免卡片被隐藏，并在新建商机/转化向导/阶段推进中提供输入 stage_id UUID 的兜底输入（仍由服务端校验阶段启用状态、outcome 与权限）。同时 crm_quote_line 归属取 seller_id，前端明细空时如实提示权限裁剪而不编造行。',
}

export const CONFIRM_BACKEND_DEFECT_GAPS: ContractGapItem[] = [
  {
    code: 'B2-FE-G22',
    level: '部分阻断',
    title: '后端缺陷 BE-B2-IDEM-REPLAY-01：幂等重放返回整表行快照而非首响应 DTO（绕过对客字段裁剪）',
    uiCodes: ['UI-02-13'],
    formalRef: 'AGENTS 幂等回放返回原结果与字段隔离要求；实测 b2/admin 联调 E2E-16',
    evidence: 'handlers/mod.rs finish_write 调 idempotency::complete 仅存 (object_type, object_id)，回放时重新拉取整行 to_jsonb 并加 replayed:true。b2.rs 共 46 处 finish_write 同模式。实测 POST /portal/quotes/{id}/confirm 首响应为 {confirmed_at, delivery_id, row_version}，同幂等键重放却返回整行 crm_quote（含 discount:0.0、seller_id、customer_id、terms 等且 confirmed_at 格式不同）。',
    handling: '不改后端。前端对确认视图采用严格白名单投影 projectCustomerQuote，重放或原响应中即使混入额外字段也不进入对客视图；已作为高优先级后端缺陷记录返回 03 修复（影响 b2.rs 内所有自定义 DTO 接口的重放一致性）。',
  },
  {
    code: 'B2-FE-G23',
    level: '部分阻断',
    title: '后端缺陷 BE-B2-CONFIRM-AUTHZ-01：报价已确认后非投递接收人调用 confirm 返回 200',
    uiCodes: ['UI-02-13'],
    formalRef: 'PRODUCT S16-02 仅投递接收人可确认；实测 b2/admin 联调 E2E-16',
    evidence: 'crates/crm/src/crm.rs confirm_quote 中 if quote.1 == "confirmed" 早退分支位于 delivery/member_id 校验之前，仅判断 quote.customer_id == principal.customer_id。实测非接收人 GET /portal/quotes/{id} 返回 409，未确认 active 报价调 confirm 也返回 409，但在报价已被确认后由非接收人调 confirm 返回 HTTP 200。',
    handling: '不改后端。本任务 UI-02-13 按派工仅交付只读视图，不在员工/客户只读界面提供代客确认按钮（前端零风险触发该越权分支）；该服务端鉴权分支缺陷已作为高风险阻塞项返回 03 修复，需后端补 member_id/投递凭据校验后复测确认接口方可放行。',
  },
]

export const CONTRACT_GAPS: ContractGapItem[] = [
  EXTRA_FORM_GAP,
  CONTACT_VALUE_MASK_GAP,
  PORTAL_QUOTE_FIELDS_GAP,
  POOL_LIST_SCOPE_GAP,
  STAGE_DICT_SCOPE_GAP,
  ...CONFIRM_BACKEND_DEFECT_GAPS,
  {
    code: 'B2-FE-G01',
    level: '文档差异',
    title: '27 页含访客 12 与客户 4 页，跨三端边界拆分',
    uiCodes: ['UI-01-01', 'UI-01-02', 'UI-01-03', 'UI-01-04', 'UI-01-05', 'UI-01-06', 'UI-01-07', 'UI-01-08', 'UI-01-09', 'UI-01-10', 'UI-01-11', 'UI-01-12', 'UI-01-13', 'UI-01-25', 'UI-01-26', 'UI-01-27', 'UI-02-13'],
    formalRef: 'PRODUCT.md §1.1/§3.1；派工说明「PC 后台线，不动前台工作区，报价含客户确认只读视图」',
    evidence: '正式 27 页含访客 12（UI-01-01~12，SSR 属 Nuxt 前台任务）与客户中心 4（UI-01-13/25/26/27）；CRM 13 页含 UI-02-13 客户页。客户门户接口 API-01-009/141、G07(132~134)、G09(135/136)、API-15-028 均未挂载于 apps/api/src/routes.rs。',
    handling: '员工后台 11 页全功能实现；访客 12 页在 admin-web 提供逐编号规格/真实快照与草稿核对视图（UI-01-10 附真实公开表单提交沙盒），公开 SSR 交付归 Nuxt 任务；客户页支持客户会话（realm=customer）真实上下文与员工只读预览，未挂载接口按钮禁用；UI-02-13 交付「客户确认只读视图」，客户确认写接口以真实客户会话在联调中实测验证，不在员工侧代点确认。',
  },
  {
    code: 'B2-FE-G02',
    level: '契约缺口',
    title: '域名改主域、跳主域修改、证书变更、复验与解绑接口未挂载',
    uiCodes: ['UI-01-15'],
    formalRef: 'PRODUCT DIFF-D-03 / TBD-13；页面清单 UI-01-15',
    evidence: 'routes.rs 仅有 POST /staff/sites/{id}/domains（API-01-012）与通用 records 读；无 cms-domain PATCH、无 /actions/cms-domain/...（API-01-041 复验、API-01-042 解绑）。后端 CreateDomain 新建 primary_flag=true 会直接取消同站旧主域 flag（未强制 verified 前置，与文档「验证完成后切换主域」不一致）。',
    handling: '仅开放新建绑定（host、primary_flag，对设主域给出影响确认）；已有域名改主域、自动跳主域开关、证书引用修改、复验、解绑全部禁用并显示契约缺口编号，不发请求。',
  },
  {
    code: 'B2-FE-G03',
    level: '契约缺口',
    title: '栏目新增、启停、修改、排序与删除接口均未挂载',
    uiCodes: ['UI-01-16'],
    formalRef: 'PRODUCT DIFF-D-04 / TBD-14；UI-01-16',
    evidence: 'routes.rs 无 /actions/cms-directory、无 cms-directory POST/PATCH（API-01-015/056/057 未实现）；仅通用 GET /records/cms-directory 可用。',
    handling: '栏目树真实读取展示（层级、position、terminal、enabled 状态与 PC/H5 切换过滤）；新增/启停/改名/拖拽排序/删除禁用说明，绝不本地拖拽后冒充已保存。',
  },
  {
    code: 'B2-FE-G04',
    level: '契约缺口',
    title: '页面主档 SM0103 手工上下架/回收路由未挂载',
    uiCodes: ['UI-01-16'],
    formalRef: 'PRODUCT UI-01-16、SM0103-1',
    evidence: 'routes.rs 无 /actions/cms-page/{id}/{action}；cms_page.status 由 create_release 发布批次在事务内原子更新为 live（cms.rs:968），draft→live 走发布快照而非手改状态。',
    handling: '展示真实 status 徽标并引导「去装修→审核通过→发布批次上线」；手工上线/下架/回收/恢复按钮禁用并说明原因。',
  },
  {
    code: 'B2-FE-G05',
    level: '契约缺口',
    title: '预览凭据签发、素材登记与素材元数据/替换/回收、自定义模型写接口未挂载',
    uiCodes: ['UI-01-17', 'UI-01-18', 'UI-01-19'],
    formalRef: 'PRODUCT DIFF-D-05 / TBD-15、UI-01-17 G24、UI-01-19',
    evidence: 'routes.rs 无 API-01-014（预览凭据）、无 cms-component/cms-template/cms-model 写路由（API-01-032 等）、无 POST /media（API-01-017）与素材回收/恢复（068/069）。已挂载 API-01-013 草稿、G24 读取等价于读 page-version 列表/详情、P0-3 上传下载接口。',
    handling: '装修页用本地安全画布 + 已保存草稿/历史版本回填（读取不改状态）+ /internal/site/render 已发布快照预览；外部预览凭据链接按钮禁用说明。素材页开放真实文件上传（SHA-256 核验）/受控下载与 cms_media 及引用明细只读查询，上传所得 file_id 可复制用于 logo_id/media_ids；素材登记入 cms_media、标签/版权/替换禁用并标缺口。',
  },
  {
    code: 'B2-FE-G06',
    level: '文档差异',
    title: '内容版本扩展字段未落独立列，发布批次不生成内容路由项',
    uiCodes: ['UI-01-18', 'UI-01-24'],
    formalRef: 'PRODUCT DIFF-D-06 / TBD-16；API-01-016 / API-01-022',
    evidence: 'cms.rs create_content_version INSERT 仅写 (content_id, revision, title, body, author_id, status, ...)，不写 site_id、price_mode、public_price、case_permission、anonymized、seo（虽表中有列）；body 为自由 JSON 且禁 script。create_release 中 content_ids 查询的是 cms_content_version.id，但只为 pages 写 cms_release_item（ cms.rs:949-982 ），内容仅更新 status/state。',
    handling: '前端将价格模式、公开价（十进制文本）、匿名脱敏确认等放入 body.fields 与 body 内保存并在详情回读 body，同时明示「独立列未落库（B2-FE-G06）」；公开价非十进制或非两位小数客户端拦截；内部成本/底价无输入框。发布页将 content_ids 传所选内容版本 ID 并在确认弹窗提示「服务端仅切内容版本状态，不生成 cms_release_item 路由」。',
  },
  {
    code: 'B2-FE-G07',
    level: '契约缺口',
    title: '推广活动/费用/弹窗与 SEO 规则/巡检写接口未挂载，经营统计属 B6',
    uiCodes: ['UI-01-21', 'UI-01-22'],
    formalRef: 'PRODUCT DIFF-D-01 / TBD-12、UI-01-21/22',
    evidence: 'routes.rs 未挂载 API-01-019/020/072/073、021/033/076~079 与任务进度查询；模块 14 报表 API-14-003 属 B6。',
    handling: '提供真实只读台账（活动、费用、弹窗、SEO 规则、问题）与 SEO 优先级/变量本地预览；写按钮禁用说明。趋势与 PV/UV 区显示「统计服务未开放」，不把 0 画成获客成本 0 元；SEO 问题不提供手工标已修复按钮。',
  },
  {
    code: 'B2-FE-G08',
    level: '契约缺口',
    title: '坐席会话接管/回复/结束写接口未挂载，AI 客服顺延 B5',
    uiCodes: ['UI-01-23', 'UI-01-11'],
    formalRef: 'PRODUCT UI-01-11/23、TBD-04、TECH §12.7',
    evidence: 'routes.rs 未挂载 API-01-080/081/082/131 与访客会话消息接口，仅有通用 GET /records/cms-chat、/records/cms-chat-line。',
    handling: '坐席台只读会话队列与消息正文（列表按服务端逐对象裁剪，失权 403 清空消息缓存），接管/回复/结束按钮禁用；AI 面板明示「AI 服务未启用（B5）· 人工/留言降级」；留资提供跳已落地线索建档或表单沙盒的真实通道。',
  },
  {
    code: 'B2-FE-G09',
    level: '契约缺口',
    title: '权限目录投影与 handler 鉴权动作不一致（me_view 只遍历 B1_PERMISSIONS）',
    uiCodes: ['全部 B2 页面'],
    formalRef: 'PRODUCT DIFF-B1-07、TBD-19/20；派工「按 me.permissions 裁剪入口、无权限返回 403 且不发业务请求」',
    evidence: 'service.rs me_view 仅遍历 B1_PERMISSIONS；目录缺 crm_lead:sm0201-1-a02~a11、crm_quote:sm0228-1-a03/a10、cms_page_version:sm0106-1-a02/a03、cms_content_version:sm0110-1-a02/a03、crm_inquiry:sm0209-1-a01/a02、crm_review:create、crm_opportunity:quote（handler 校验 crm_opportunity:quote，目录写 crm_quote:create）、crm_lead|crm_customer:follow 等；crm_contact:list、crm_pool:list 等多张表无 list 目录点。create_opportunity handler 校验 crm_customer:update。',
    handling: 'me.permissions 显式匹配优先（exact）；目录盲区动作仅对持有声明的同域目录权限点者开放入口（proxy，b2Permissions.ts 逐一列明），服务端一旦 403 立即写入内存拒绝集合隐藏/锁定该动作并展示原因，绝不重发。路由守卫在进入页面前按目录权限拦截（直输无权限 URL 到 /403 且零业务请求）。',
  },
  {
    code: 'B2-FE-G10',
    level: '文档差异',
    title: '状态机尾码分支与客户五维动作路由差异',
    uiCodes: ['UI-01-20', 'UI-02-02', 'UI-02-05', 'UI-02-10', 'UI-02-12'],
    formalRef: 'PRODUCT §5.1 尾码映射表、SM0101-1/SM0119-1/SM0228-1/SM0202；TECH §12.2',
    evidence: 'cms.rs transition_form 对 draft/disabled 均用 sm0116-1-a01（无 a02 分支）；transition_submission 对 pending/failed 均用 sm0119-1-a04（无 a05，传 a05 会 422）；lead_pool_action 仅 a03 走入池（a04 转 transition_lead 必 422）；transition_opportunity paused 输单也用 sm0223-1-a06（无 a07），lost→open(a03) 未实现；transition_quote 支持 a01/a02/a03/a09(draft)/a10(active)，a11(confirmed) 与 a04 未实现，且 a03(pending→active) 不校验 approval_id；routes.rs 未挂载 /actions/crm-customer/... 与 /actions/cms-domain/...；CMS 版本/表单/咨询流转与报价/复核流转服务函数未比对 If-Match（lead/入池/阶段/发布/投递等强制比对）。',
    handling: '按后端真实支持的尾码构造按钮（表单启停 a01/a03、判无效 a04、入池统一 a03、商机 open/paused 输单 a06 且激活仅 paused a02、报价出具 a02/作废 a09/a10）；未实现边禁用说明；quote pending→active a03 因后端不验审批凭据而不开放绕过审批按钮。所有写请求仍统一带 If-Match（各接口真实基准版本）与幂等键、CSRF，成功后重读原单。',
  },
  {
    code: 'B2-FE-G11',
    level: '契约缺口',
    title: '模块 13 待办接口参数/返回与 PRODUCT 第 8 章差异',
    uiCodes: ['UI-13-01', 'UI-13-03', 'UI-02-01'],
    formalRef: 'PRODUCT §8.2/§8.3 TD-01~10、API-13-001/003/004',
    evidence: 'handlers/b2.rs TodoQuery 仅有 status、limit（未解析 scope/due/cursor）；crm.rs list_todos SQL 固定 WHERE account_id=principal.account_id（传 scope=team 会返回本人数据而非 13_003_TEAM）；返回 urgency 为整数、无 page/next_cursor；todo_target 仅返回 {object_type, object_id, title}（无 route/node）且不检查 status=open（只校验 account_id 相等，非本人返回 404 而非 409 13_004_STALE）；/staff/desk/overview（API-13-001）未挂载；crm_follow 办结 first_follow 待办的条件是写入 first_response_at（首次有效双向响应，crm.rs:1590），计划完成/取消同步 done/void（crm.rs:1954）。',
    handling: '只向服务端请求本人 open 待办（status/limit），团队 Tab 禁用说明且绝不把本人数据冒充团队；today/late/week 在已返回集合上按 due_at 本地筛选并注明口径；去办理前校验本地行 status===open，调 API-13-004 后用 object_type 白名单映射站内安全路由（拒绝外部 URL），打开后重读验证仍 open、不提供任何手工办结/已读办结按钮；非本人/失效导致 403/404 时移除行并清空右侧摘要。工作台卡片由 /desk/todos 与获准原单接口聚合，403/未开放显示「—」而非 0。',
  },
  {
    code: 'B2-FE-G12',
    level: '文档差异',
    title: '通用记录列表无服务端筛选分页参数，部分 DTO 字段窄且严格拒绝未知字段',
    uiCodes: ['全部列表页'],
    formalRef: 'PRODUCT §3.2/§3.3 公共交互、API-02-030~033',
    evidence: 'records.rs RecordQuery 仅有 limit（且列表 SQL 未使用 limit，全量后逐对象鉴权返回 {items}，忽略 status/site_id/customer_id 等 query）；PatchLead 仅 company/person/region；PatchCustomer 为 name/short_name/industry/scale/region（无 credit_code）；PatchOpportunity 仅 name；models.rs 所有写 DTO 均 #[serde(deny_unknown_fields)]（ReasonOnly 仅 reason，PlanActionReq 仅 reason/follow_id，PoolActionReq 仅 reason/pool_id）。',
    handling: '列表从服务端获取已按数据范围裁剪的 items 后在前端做筛选、排序、分页（默认 20 条）并同步 URL query；编辑抽屉只提交 DTO 白名单内变更字段（空变更客户端预拦截）；暂停恢复日期/输单类别/无效原因等并入允许的 reason 文本，绝不发送未知字段触发 422。',
  },
  {
    code: 'B2-FE-G13',
    level: '契约缺口',
    title: 'CRM 数据范围、关系维护写接口与客户合并/回收站接口差异',
    uiCodes: ['UI-02-02', 'UI-02-03', 'UI-02-05', 'UI-02-06', 'UI-02-07', 'UI-02-10'],
    formalRef: 'PRODUCT DIFF-D-10/11/13/14、TBD-22/23/25/30',
    evidence: 'create_lead 初态 assignment=pending、owner_id=NULL，sales 规则 self_and_collab 下未分配线索在分配前不出现在该销售列表（主管 all_authorized 可见并分配后销售可见）；load_target 对 crm_pool/crm_review/crm_inquiry/crm_quote_delivery 等未设置 owner_employee_id/dept_id，self_and_collab 下销售拉取 crm_pool 或执行 review action 会空集/403（claim 有专门 all_authorized 规则）。线索合并 POST /leads/{id}/merge、客户删除申请 /delete-requests、协作申请 /collaboration-requests、归属申诉 /ownership-appeals 均已挂载（线索合并将源行 status=invalid 并写 merged_to）；客户合并 merge-requests（API-02-010）未挂载，复核 approved 对 kind 不在 delete/collaboration/ownership 内时不执行合并；/actions/crm-contact 等 PATCH 未挂载、离职 SM0205-1/协作撤销 SM0217-1/意向产品手工写/客户回收站恢复/商机日常 transfer 均未挂载。',
    handling: '按真实数据范围渲染与提示；跨角色协作/归属申诉按「销售发起→主管在复核列表裁定」闭环；销售公海领取若因池列表空无法选池，提供显式池编号输入兜底（仍走 POST /pools/{id}/claims 真实鉴权）。已挂载的线索合并、删除申请、协作申请/申诉/裁定全部开放；未挂载的客户合并提交、联系方式修改/离职/撤权/回收站恢复/商机转交禁用并显示缺口编号。',
  },
  {
    code: 'B2-FE-G14',
    level: '顺延项',
    title: '文件/导出 P0-3 A 版最小能力与配额说明',
    uiCodes: ['UI-01-19', 'UI-02-02', 'UI-02-05', 'UI-02-12'],
    formalRef: 'TECH §12.2/§12.7、PRODUCT P0-3',
    evidence: 'files.rs upload_init 允许 MIME：text/plain、text/csv、application/pdf、image/png、image/jpeg、application/json、application/octet-stream；complete 为 base64 + sha256 十六进制摘要核验，落 sys_file(status=ready, private) + sys_file_blob；download_file 每次鉴权并写审计，返回非 JSON 文件流（前端不能用 apiRequest JSON 解析下载内容，需 fetch credentials:include 读取 blob）；export_records 仅支持 crm-lead/crm-customer/crm-opportunity/crm-quote，生成 CSV 返回 202 {file_id, status:done} 并再次下载需鉴权。',
    handling: '前端自实现 sha256Hex（crypto.subtle）+ base64 编码后调用真实上传/核验接口；下载用 fetch 带 Cookie 获取 Blob 触发保存（不经 apiRequest JSON 包装）；另注意 sys-file/sys-upload 不在 records.rs map_resource 中（通用列表返回 404），素材页只展示本会话真实上传回执与按 file_id 下载核验，不伪造全量文件库列表；导出限定 4 类支持对象并提示按服务端字段权限掩码/裁剪，导出后用返回 file_id 走受控下载，不宣称 OSS 直传或 PDF/Excel 导出。',
  },
  {
    code: 'B2-FE-G15',
    level: '顺延项',
    title: '定时发布、产品演示写接口、销售流程与分配规则配置接口顺延',
    uiCodes: ['UI-01-24', 'UI-02-03', 'UI-02-09', 'UI-02-11', 'UI-01-13'],
    formalRef: 'TECH §12.7、PRODUCT §1.2/§2.2',
    evidence: 'create_release INSERT 未写 scheduled_at 且立即置 active（cms.rs:932-948），publish_scheduled 为空实现（cms.rs:2092）；crm_demo 业务写路由（预约/确认/开始/完成/缺席/取消/改期）均未挂载；crm_pipeline/crm_stage 新建启停（API-02-028/029/065/066）与 crm_route_rule/crm_route_member 写路由未挂载；客户成员邀请/审核属模块 09 未交付（TBD-05）。',
    handling: '定时发布时间选择器禁用并说明服务端当前固定即时生效；UI-02-11、UI-02-09 与分配规则/成员区提供真实只读数据与禁用原因；不在后台伪造客户成员邀请或自动生效时间。',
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
    apis: [{ code: 'API-01-001/003/004', label: '快照 + 表单读取/提交', state: 'backend-ready', note: '窗口派生状态由 starts_at/ends_at 计算；cms_campaign 写接口未挂载' }],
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
      { code: 'API-01-002', label: '公开站内搜索 API', state: 'deferred', note: '后端 routes.rs 未挂载 API-01-002；本核对视图在已读取的当前生效快照 blocks 上做本地文本匹配演示并明确标注范围' },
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
      { code: 'API-01-003', label: 'GET /public/forms/{id}', state: 'backend-ready', note: '已挂载，返回 revision 与公开字段子集' },
      { code: 'API-01-004', label: 'POST /public/forms/{id}/submissions', state: 'backend-ready', note: '已挂载，原始记录独立保存后交接 CRM' },
      { code: 'API-01-026~028', label: '访客附件上传核验', state: 'deferred', note: '未在 routes.rs 挂载；沙盒不收附件文件，不伪造附件 URL' },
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
      { code: 'API-01-006~008/080~082/131', label: '会话创建/消息/坐席接管', state: 'deferred', note: '后端 routes.rs 未挂载；仅通用 GET /records/cms-chat、cms-chat-line 可读真实会话台账' },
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
  const component = typeof r.component === 'string' ? r.component : ''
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
