<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage, ElMessageBox } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import QuoteSheet from '@/components/b2/QuoteSheet.vue'
import { crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { portalApi } from '@/lib/api'
import { useSessionStore } from '@/stores/session'
import { projectCustomerQuote, type CustomerQuoteView } from '@/lib/b2Logic'
import type { ContextOption } from '@/types/api'
import { formatDateTime } from '@/lib/time'
import { str, type Row } from '@/lib/b2Types'
import { ApiClientError } from '@/lib/http'

const props = defineProps<{ section: 'home' | 'company' | 'downloads' | 'renewals' }>()
const router = useRouter()
const session = useSessionStore()
const ctx = provideB2Context()

const META = {
  home: { title: '客户服务中心首页', ui: 'UI-01-13', desc: '按门户开放策略、当前成员权限与已交付模块渲染菜单；对客报价区仅展示已投递生效版本' },
  company: { title: '我的企业与成员', ui: 'UI-01-25', desc: '客户会话读取本企业成员列表（API-01-132）、编辑部门职务（133）与停用成员撤权（134）；邀请注册属模块 09 顺延' },
  downloads: { title: '资料下载中心', ui: 'UI-01-26', desc: '原单与文件附件同时对当前成员开放才可见可下载；不直链对象存储，每次重新鉴权' },
  renewals: { title: '我的续费', ui: 'UI-01-27', desc: '永久软件使用权与周期服务期限分开；续费意向不自动签合同、不扣款、不延长授权' },
}

const meta = computed(() => META[props.section])
const contexts = ref<ContextOption[]>([])
const loading = ref(false)
const contextError = ref<unknown>(null)
const switching = ref(false)

const lookupQuoteId = ref('')
const quoteLoading = ref(false)
const quoteError = ref<unknown>(null)
const customerQuote = ref<CustomerQuoteView | null>(null)

const renewalNote = ref('')
const selectedRightPreview = ref(false)

// ---------------- UI-01-25 本企业成员（API-01-132/133/134，仅 realm=customer 调用） ----------------
const members = ref<Row[]>([])
const membersLoading = ref(false)
const membersError = ref<unknown>(null)
const portalAdminAllowed = ref(false)
const portalAdminDenyCode = ref('')
const portalMemberDeniedKey = ref('')

const editMemberOpen = ref(false)
const editMemberRow = ref<Row | null>(null)
const editMemberForm = reactive({ department: '', job_title: '' })
const editMemberSaving = ref(false)
const editMemberError = ref('')

const disableMemberOpen = ref(false)
const disableMemberRow = ref<Row | null>(null)
const disableMemberReason = ref('')
const disableMemberSaving = ref(false)
const disableMemberError = ref('')

async function loadMembers(force = false) {
  members.value = []
  membersError.value = null
  portalAdminAllowed.value = false
  portalAdminDenyCode.value = ''
  if (!isCustomer.value) return
  // 只有服务端 GET /portal/members 返回 200（已校验企业管理员）才展示成员名单与管理入口；
  // 在发起请求前即按成员占位去重（同时覆盖在途并发重复调用与普通成员 403 后的会话内重入），
  // 普通成员 403 01_132_FORBIDDEN 后不重复请求、不显示编辑/停用按钮；切换企业上下文时重置该键。
  const accountKey = session.me?.member_id || session.me?.account_id || 'self'
  const denyKey = String(accountKey)
  if (!force && portalMemberDeniedKey.value && portalMemberDeniedKey.value === denyKey) {
    if (portalAdminDenyCode.value !== '01_132_FORBIDDEN') {
      // 同一上下文正在加载中：直接复用在途请求，避免并发重发
      return
    }
    portalAdminDenyCode.value = '01_132_FORBIDDEN'
    return
  }
  portalMemberDeniedKey.value = denyKey
  portalAdminDenyCode.value = 'loading'
  membersLoading.value = true
  try {
    members.value = await crmB2Api.portalMembers()
    portalAdminAllowed.value = true
    portalAdminDenyCode.value = ''
  } catch (err) {
    if (err instanceof ApiClientError && err.status === 403 && err.code === '01_132_FORBIDDEN') {
      portalAdminDenyCode.value = err.code
      portalMemberDeniedKey.value = denyKey
      portalAdminAllowed.value = false
    } else {
      membersError.value = err
      // 非权限类错误允许用户点刷新重试，不长期锁死占位
      portalMemberDeniedKey.value = ''
      portalAdminDenyCode.value = ''
    }
  } finally {
    membersLoading.value = false
  }
}

function openEditMember(row: Row) {
  editMemberRow.value = row
  editMemberForm.department = str(row, 'department')
  editMemberForm.job_title = str(row, 'job_title')
  editMemberError.value = ''
  editMemberOpen.value = true
}

async function submitEditMember() {
  const row = editMemberRow.value
  if (!row) return
  editMemberError.value = ''
  const body: { department?: string; job_title?: string } = {}
  if (editMemberForm.department.trim() !== str(row, 'department')) body.department = editMemberForm.department.trim()
  if (editMemberForm.job_title.trim() !== str(row, 'job_title')) body.job_title = editMemberForm.job_title.trim()
  if (Object.keys(body).length === 0) {
    editMemberError.value = '部门与职务均未变更（修改为空将返回 422 01_133_PROFILE_EMPTY）'
    return
  }
  editMemberSaving.value = true
  try {
    await crmB2Api.patchPortalMember(str(row, 'id'), body, Number(row.row_version || 1))
    editMemberOpen.value = false
    ElMessage.success('成员部门/职务已更新（If-Match 版本校验通过；不会修改全局身份或权限）')
    await loadMembers(true)
  } catch (err) {
    editMemberError.value = err instanceof Error ? err.message : String(err)
  } finally {
    editMemberSaving.value = false
  }
}

function openDisableMember(row: Row) {
  disableMemberRow.value = row
  disableMemberReason.value = ''
  disableMemberError.value = ''
  disableMemberOpen.value = true
}

async function submitDisableMember() {
  const row = disableMemberRow.value
  if (!row) return
  disableMemberError.value = ''
  if (!disableMemberReason.value.trim()) {
    disableMemberError.value = '请填写停用原因（1~500 字，写入审计依据）'
    return
  }
  disableMemberSaving.value = true
  try {
    const res = await crmB2Api.disablePortalMember(str(row, 'id'), disableMemberReason.value.trim(), Number(row.row_version || 1))
    disableMemberOpen.value = false
    ElMessage.success(`成员已停用（state=disabled）：已撤销其在本企业的 ${Number(res.sessions_revoked || 0)} 个会话，并同步撤销角色绑定与未用邀请`)
    await loadMembers(true)
  } catch (err) {
    disableMemberError.value = err instanceof Error ? err.message : String(err)
  } finally {
    disableMemberSaving.value = false
  }
}

const currentCompany = computed(() => {
  const hit = contexts.value.find((c) => c.current)
  return hit?.company || '按当前客户会话企业标识核验'
})
const currentSiteHost = computed(() => contexts.value.find((c) => c.current)?.host || session.me?.site_id || '—')
const isCustomer = computed(() => session.me?.realm === 'customer')

const allowedMenu = computed(() => [
  { label: '对客报价查看（已投递）', path: '/crm/quotes/view', show: session.can('API-02-136') || session.can('API-02-020') || !isCustomer.value },
  { label: '我的企业与成员', path: '/portal/company', show: true },
  { label: '资料下载中心', path: '/portal/downloads', show: true },
  { label: '我的续费', path: '/portal/renewals', show: true },
  { label: '我的首页（客户服务中心）', path: '/portal/home', show: true },
].filter((m) => m.show))

const deferredMenus = ['我的合同（B3）', '我的项目（B3）', '我的工单（B3）', '我的账单（B4）', '我的发票（B4）', '帮助中心（B5）', '客户消息中心（B6）', '账号设置（模块 09 客户侧顺延）']

async function loadContexts() {
  loading.value = true
  contextError.value = null
  try {
    if (session.can('API-09-087')) {
      contexts.value = await portalApi.contexts()
      session.contexts = contexts.value
    } else {
      contexts.value = []
    }
  } catch (err) {
    contextError.value = err
    contexts.value = []
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadContexts().then(() => {
    const q = routeQueryQuote()
    if (q) {
      lookupQuoteId.value = q
      void lookupQuote()
    }
    if (props.section === 'company') void loadMembers()
  })
})

function routeQueryQuote(): string {
  const params = new URLSearchParams(window.location.search)
  return params.get('quote') || ''
}

async function switchSpace(item: ContextOption) {
  if (!item.member_id || switching.value) return
  try {
    await ElMessageBox.confirm(
      `确认切换到「${item.company}」（站点 ${item.host || item.site_id.slice(0, 8)}）？切换将清空当前报价查询缓存与未提交内容。`,
      '切换客户企业与站点',
      { type: 'warning', confirmButtonText: '确认切换', cancelButtonText: '取消' },
    )
  } catch {
    return
  }
  switching.value = true
  try {
    await session.switchCustomerSpace(item.member_id)
    customerQuote.value = null
    lookupQuoteId.value = ''
    quoteError.value = null
    members.value = []
    membersError.value = null
    portalAdminAllowed.value = false
    portalAdminDenyCode.value = ''
    portalMemberDeniedKey.value = ''
    await loadContexts()
    if (props.section === 'company') await loadMembers()
    ElMessage.success('已切换客户空间并清空上一企业的视图与缓存')
  } catch (err) {
    ElMessage.error(err instanceof Error ? err.message : '空间切换失败')
  } finally {
    switching.value = false
  }
}

async function lookupQuote() {
  const id = lookupQuoteId.value.trim()
  if (!id || quoteLoading.value) return
  quoteError.value = null
  customerQuote.value = null
  if (!isCustomer.value) {
    ElMessage.info('员工查看对客报价请使用「报价客户确认只读视图」（UI-02-13），或切换到客户会话体验真实 API-02-020')
    void router.push({ path: '/crm/quotes/view', query: { quote: id } })
    return
  }
  if (!session.can('API-02-136') && !session.can('API-02-020')) {
    quoteError.value = new Error('当前客户账号缺少报价查看权限点（API-02-020 crm_quote:read），未发送查询请求。')
    return
  }
  quoteLoading.value = true
  try {
    const raw = await crmB2Api.portalQuoteView(id)
    customerQuote.value = projectCustomerQuote(raw)
  } catch (err) {
    quoteError.value = err
    customerQuote.value = null
  } finally {
    quoteLoading.value = false
  }
}
</script>

<template>
  <div class="page-wrap customer-section" :data-ui-code="meta.ui">
    <PageHeader :title="meta.title" :ui-code="meta.ui" :description="meta.desc">
      <template #breadcrumb>{{ isCustomer ? '客户中心 PC / 官网管理' : '员工 PC 后台 / 官网管理 / 客户中心页面预览' }} / {{ meta.title }}</template>
      <template #actions>
        <el-tag :type="isCustomer ? 'success' : 'info'">{{ isCustomer ? '客户身份域真实会话' : '员工侧客户视图预览' }}</el-tag>
        <el-button :loading="loading" @click="loadContexts">刷新上下文</el-button>
      </template>
    </PageHeader>

    <ContractGapAlert v-if="section === 'home'" :codes="['B2-FE-G01', 'B2-FE-G15']" />
    <ContractGapAlert v-else-if="section === 'company'" :codes="['B2-FE-G01', 'B2-FE-G15']" />
    <ContractGapAlert v-else :codes="['B2-FE-G01']" />

    <!-- 企业与站点横幅 -->
    <div class="context-banner" data-test="portal-context-banner">
      <div>
        <div class="muted" style="font-size: 12px">当前企业全名</div>
        <strong style="font-size: 18px">{{ isCustomer ? currentCompany : '员工预览 · 客户会话进入后展示企业全名' }}</strong>
      </div>
      <div>
        <div class="muted" style="font-size: 12px">当前站点 / 准入域</div>
        <span class="mono">{{ currentSiteHost }}</span>
      </div>
      <div>
        <div class="muted" style="font-size: 12px">企业 ID / 客户会话约束</div>
        <span class="mono">{{ session.me?.customer_id || '未绑定客户（员工后台账号）' }}</span>
      </div>
    </div>

    <ErrorBanner :error="contextError" title="上下文列表读取失败" @close="contextError = null" />

    <!-- UI-01-13 首页 -->
    <template v-if="section === 'home'">
      <div class="panel">
        <div class="panel-title">当前可见菜单（已交付模块 ∩ 权限 ∩ 门户开放；未交付模块置灰不可点）</div>
        <div class="menu-cards">
          <button v-for="m in allowedMenu" :key="m.path" type="button" class="menu-card" :class="{ current: m.path === '/portal/home' }" @click="router.push(m.path)">{{ m.label }}</button>
        </div>
        <div class="actions-row" style="margin-top: 12px">
          <el-tooltip v-for="d in deferredMenus" :key="d" content="所属批次未交付（B3–B6 / 模块 09 客户侧），不生成跳转 404 的假入口" placement="top">
            <span><el-button size="small" disabled>{{ d }}</el-button></span>
          </el-tooltip>
        </div>
      </div>

      <div class="panel" v-if="isCustomer">
        <div class="panel-title">切换企业与站点（调用 API-09-018 轮换会话并清空旧上下文）</div>
        <el-table :data="contexts" size="small" border>
          <el-table-column prop="company" label="企业全名" min-width="180" />
          <el-table-column prop="host" label="站点域名/标识" min-width="160" />
          <el-table-column label="当前空间" width="100"><template #default="{ row }">{{ row.current ? '当前' : '' }}</template></el-table-column>
          <el-table-column label="操作" width="140">
            <template #default="{ row }">
              <el-button size="small" type="primary" plain :disabled="row.current || !row.member_id || switching" @click="switchSpace(row)">切换到此空间</el-button>
            </template>
          </el-table-column>
        </el-table>
        <EmptyBlock v-if="!contexts.length" description="暂无可切换的其他企业空间" />
      </div>

      <div class="panel">
        <div class="panel-title">对客报价区（G36 开放边界：仅已投递且 active/confirmed 的当前版本）</div>
        <p class="muted" style="font-size: 13px">
          后端未挂载对客报价列表接口 API-01-141（G36），因此这里不伪造报价列表、不展示任何草稿或内部报价；客户会话可凭销售提供的报价 ID 直接调用真实投递报价接口 <code>GET /portal/quotes/{id}</code>（API-02-020）核对本人有效投递。
        </p>
        <div class="query-bar">
          <el-input v-model="lookupQuoteId" placeholder="输入报价 ID UUID（须已投递给当前成员）" class="mono" style="width: 360px" data-test="portal-quote-id" />
          <el-button type="primary" :loading="quoteLoading" data-test="portal-quote-lookup" @click="lookupQuote">{{ isCustomer ? '查询我收到的报价' : '转到报价只读视图' }}</el-button>
        </div>
        <ErrorBanner :error="quoteError" title="报价不可见或查询被拒绝" @close="quoteError = null" />
        <QuoteSheet
          v-if="customerQuote"
          :quote="customerQuote"
          readonly-note="客户中心只读核对视图：确认写操作不在此代客提交（后台派工为只读视图）"
        />
        <EmptyBlock v-else description="暂无已查询的对客报价。无可见报价时不显示草稿报价，请联系您的销售获取投递。" />
      </div>
    </template>

    <!-- UI-01-25 企业与成员 -->
    <template v-else-if="section === 'company'">
      <div class="panel">
        <div class="panel-title">
          <span>本企业成员（API-01-132 /portal/members）</span>
          <ActionButton v-if="isCustomer && portalAdminAllowed" rule-id="portalMember.read" label="刷新成员列表" size="small" :loading="membersLoading" test-id="reload-portal-members" @click="loadMembers(true)" />
        </div>
        <el-alert
          v-if="isCustomer && portalAdminAllowed"
          type="info"
          :closable="false"
          show-icon
          title="企业管理员专属成员管理（服务端 RBAC 132/133/134 + member_role 双重校验）"
          description="停用成员将写入 state=disabled，并撤销其在本企业的会话、角色绑定与未用邀请（禁止停用本人、禁止移除最后一名管理员，返回 409 01_134_MEMBER_PROTECTED）。普通成员无权查看成员名单或执行成员管理。成员邀请/注册审核链路属模块 09 顺延未开放。"
          style="margin-bottom: 14px"
        />
        <template v-if="isCustomer">
          <el-alert
            v-if="portalAdminDenyCode"
            type="info"
            :closable="false"
            show-icon
            title="当前账号为本企业普通成员（非企业管理员），成员管理仅企业管理员可用"
            :description="`服务端按企业管理员逐对象校验返回 403 ${portalAdminDenyCode}（API-01-132/133/134）：本视图不展示企业成员名单，不提供编辑/停用入口，也不会重复请求该接口。如需管理成员请联系本企业管理员，或在上方切换身份空间。`"
            style="margin-bottom: 14px"
            data-test="portal-member-non-admin-note"
          />
          <ErrorBanner v-if="membersError" :error="membersError" title="本企业成员读取失败" @close="membersError = null" />
          <el-table v-if="portalAdminAllowed && !membersError" :data="members" size="small" border v-loading="membersLoading" row-key="id" data-test="portal-members-table">
            <el-table-column prop="name" label="成员姓名" min-width="150" />
            <el-table-column label="部门 department" min-width="150"><template #default="{ row }">{{ row.department || '—' }}</template></el-table-column>
            <el-table-column label="职务 job_title" min-width="150"><template #default="{ row }">{{ row.job_title || '—' }}</template></el-table-column>
            <el-table-column label="状态" width="120"><template #default="{ row }"><StatusPill :value="row.state" :label="row.state === 'active' ? '有效成员' : '已停用'" /></template></el-table-column>
            <el-table-column label="版本" width="80"><template #default="{ row }">v{{ row.row_version }}</template></el-table-column>
            <el-table-column label="管理操作" width="240" fixed="right">
              <template #default="{ row }">
                <div class="actions-row">
                  <ActionButton
                    rule-id="portalMember.update"
                    label="编辑资料"
                    size="small"
                    :disabled-reason="row.state !== 'active' ? '成员已失效/停用，不可编辑（01_133_MEMBER_DISABLED）' : ''"
                    :test-id="`portal-member-edit-${row.id}`"
                    @click="openEditMember(row)"
                  />
                  <ActionButton
                    rule-id="portalMember.disable"
                    label="停用"
                    size="small"
                    type="danger"
                    plain
                    :disabled-reason="String(row.id) === String(session.me?.member_id) ? '不允许停用本人（01_134_MEMBER_PROTECTED）' : row.state !== 'active' ? '仅有效成员可停用' : ''"
                    :test-id="`portal-member-disable-${row.id}`"
                    @click="openDisableMember(row)"
                  />
                </div>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="portalAdminAllowed && !members.length && !membersLoading && !membersError" description="未查询到本企业成员记录" />
        </template>
        <template v-else>
          <el-alert type="info" :closable="false" show-icon title="员工侧客户视图预览（只读，不调用客户身份域成员接口）" description="API-01-132~134 要求 principal.realm=customer，员工会话调用将被服务端 403 拒绝（01_132_MEMBER_SCOPE）。请以客户账号登录客户中心体验真实成员列表、编辑与停用。" style="margin-bottom: 12px" />
          <el-table :data="contexts" size="small" border>
            <el-table-column label="成员关系" min-width="180"><template #default="{ row }"><span class="mono">{{ row.member_id || '—' }}</span></template></el-table-column>
            <el-table-column prop="company" label="本企业（仅当前上下文）" min-width="200" />
            <el-table-column prop="site_id" label="准入站点" min-width="180" />
            <el-table-column label="状态" width="140"><template #default="{ row }"><StatusPill value="active" :label="row.current ? '当前成员空间' : '有效空间关系'" /></template></el-table-column>
          </el-table>
        </template>
        <div class="actions-row" style="margin-top: 12px">
          <el-tooltip content="客户自助邀请/注册审核链路属模块 09（B2-FE-G15 / TECH §14.5）" placement="top"><span><el-button type="primary" disabled>邀请企业成员（模块 09 顺延未开放）</el-button></span></el-tooltip>
        </div>
      </div>
    </template>

    <!-- UI-01-26 资料下载 -->
    <template v-else-if="section === 'downloads'">
      <div class="panel">
        <div class="panel-title">开放给当前成员的资料（按原单分组）</div>
        <p class="muted" style="font-size: 13px">可见条件：原单（合同/项目等，B3）与文件附件同时对当前成员开放。下载必须走服务端受控内容接口逐次鉴权，不拼接对象存储 URL，不复用过期凭证（416 RANGE_INVALID 重新取元信息后续传）。</p>
        <EmptyBlock description="暂无开放给您的资料（原单分组列表接口 API-15-028 未挂载，且合同/项目模块属 B3；不显示任何未授权文件数量或文件名）" />
      </div>
    </template>

    <!-- UI-01-27 我的续费 -->
    <template v-else>
      <div class="panel">
        <div class="panel-title">服务权益口径说明（非客户资产数据，真实权益源 API-07-007 属模块 07 B4）</div>
        <div class="renewal-type-grid">
          <div class="rtype-card"><strong>永久软件使用权</strong><p>永久授权单独成卡展示，<strong>不显示「到期失效」误导文案</strong>；仅其附带的周期性升级/运维服务有服务期限。</p></div>
          <div class="rtype-card"><strong>周期性服务期限</strong><p>展示许可期限、权益内容、剩余额度与有效截止日期（业务时区），临期显示剩余天数；当前后端未接入 B4 权益源。</p></div>
        </div>
        <EmptyBlock description="暂无可续服务（真实权益主档依赖模块 07 B4；不展示内部商机编号、内部价格或销售跟进笔记）" />
        <el-divider content-position="left">续费意向提交预览（G09 API-01-135 未挂载，按钮禁用）</el-divider>
        <el-form label-position="top" @submit.prevent>
          <el-form-item label="续费说明 note（选填，≤500 字）"><el-input v-model="renewalNote" type="textarea" :rows="3" maxlength="500" show-word-limit /></el-form-item>
        </el-form>
        <div class="actions-row">
          <el-tooltip content="G09 续费接口未挂载（B2-FE-G01），按钮禁用且不发请求" placement="top"><span><el-button type="primary" disabled>提交续费意向（接口未开放）</el-button></span></el-tooltip>
          <el-button link @click="selectedRightPreview = !selectedRightPreview">查看续费规则确认文案</el-button>
        </div>
        <el-alert v-if="selectedRightPreview" type="info" :closable="false" style="margin-top: 10px" title="续费意向确认文案" description="提交续费意向将通知负责人，不产生新合同、不扣款、不自动延长授权期限。同一权益同一周期重复提交由服务端 renewal_id / 业务幂等去重；已结或已定周期返回 409 01_135_RENEW_CLOSED。" />
      </div>
    </template>

    <div class="muted" style="font-size: 12px">客户会话 CSRF 驻留内存；401 回当前身份域登录页，不混用员工域与客户域 Cookie 缓存。{{ isCustomer ? formatDateTime(new Date().toISOString()) : '' }}</div>

    <!-- 编辑成员部门/职务弹窗（API-01-133） -->
    <el-dialog v-model="editMemberOpen" title="编辑本企业成员资料（API-01-133）" width="480px" data-test="portal-member-edit-dialog">
      <div v-if="editMemberError" class="field-error-msg" role="alert" data-test="portal-member-edit-error">{{ editMemberError }}</div>
      <el-form label-position="top" @submit.prevent="submitEditMember">
        <el-form-item label="部门 department（≤100 字）"><el-input v-model="editMemberForm.department" maxlength="100" data-test="portal-member-dept-input" /></el-form-item>
        <el-form-item label="职务 job_title（≤100 字）"><el-input v-model="editMemberForm.job_title" maxlength="100" data-test="portal-member-title-input" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="editMemberOpen = false">取消</el-button>
        <el-button type="primary" :loading="editMemberSaving" data-test="submit-portal-member-edit" @click="submitEditMember">保存修改</el-button>
      </template>
    </el-dialog>

    <!-- 停用成员确认弹窗（API-01-134） -->
    <el-dialog v-model="disableMemberOpen" :title="`停用企业成员 · ${str(disableMemberRow, 'name')}`" width="500px" data-test="portal-member-disable-dialog">
      <el-alert type="warning" :closable="false" show-icon title="停用即离职撤权、撤销会话与角色绑定" description="服务端将该成员 iam_member.state 置 disabled，撤销其在本企业的有效会话、角色绑定与未用邀请码。禁止停用本人，禁止移除最后一名企业管理员（返回 409 01_134_MEMBER_PROTECTED）。" style="margin-bottom: 12px" />
      <div v-if="disableMemberError" class="field-error-msg" role="alert" data-test="portal-member-disable-error">{{ disableMemberError }}</div>
      <el-input v-model="disableMemberReason" type="textarea" :rows="3" maxlength="500" placeholder="填写停用原因（1~500 字）" data-test="portal-member-disable-reason" />
      <template #footer>
        <el-button @click="disableMemberOpen = false">取消</el-button>
        <el-button type="danger" :loading="disableMemberSaving" :disabled="!disableMemberReason.trim()" data-test="submit-portal-member-disable" @click="submitDisableMember">确认停用并撤销会话</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.context-banner {
  background: #08162f;
  color: #f5faff;
  border-radius: 10px;
  padding: 18px 22px;
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 20px;
}
.context-banner .muted {
  color: #b6c8e2;
}
.menu-cards {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  gap: 12px;
}
.menu-card {
  border: 1px solid #1553c7;
  color: #1553c7;
  background: #f2f7ff;
  border-radius: 8px;
  padding: 16px;
  font-weight: 600;
  cursor: pointer;
  text-align: left;
}
.menu-card.current {
  background: #1553c7;
  color: #fff;
}
.renewal-type-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
}
.rtype-card {
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 16px;
  background: #f8faff;
}
.rtype-card p {
  margin: 8px 0 0;
  font-size: 13px;
}
</style>
