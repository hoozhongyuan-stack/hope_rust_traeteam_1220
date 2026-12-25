<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { deriveTermState } from '@/lib/b2Logic'
import { paginate } from '@/lib/collection'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { formatDateTime, localInputToRfc3339 } from '@/lib/time'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const ctx = provideB2Context()

const assignments = ref<Row[]>([])
const collaborators = ref<Row[]>([])
const protections = ref<Row[]>([])
const reviews = ref<Row[]>([])
const customers = ref<Row[]>([])
const employees = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const tab = ref(typeof route.query.tab === 'string' ? route.query.tab : 'reviews')
const customerFilter = ref(typeof route.query.customer === 'string' ? route.query.customer : '')
const reviewStateFilter = ref('pending')
const reviewPage = ref(1)

// 弹窗通用
const dlg = reactive({ type: '', open: false, saving: false, error: '', reason: '', customer_id: '', employee_id: '', role: 'collaborator', grants: ['view', 'follow'] as string[], endsLocal: '', startsLocal: '', duplicateId: '', primaryId: '', focusReviewId: '' })
const mergeChoiceSource = reactive<Record<string, 'primary' | 'duplicate'>>({ name: 'primary', industry: 'primary', region: 'primary', phone: 'duplicate' })

const GRANT_OPTIONS = [
  { value: 'view', label: '查看基本资料（view）' },
  { value: 'follow', label: '跟进沟通（follow）' },
  { value: 'edit', label: '基础资料编辑（edit，受规则约束）' },
]

const filteredReviews = computed(() =>
  reviews.value.filter((r) => {
    if (reviewStateFilter.value && str(r, 'state') !== reviewStateFilter.value) return false
    if (customerFilter.value && str(r, 'customer_id') !== customerFilter.value) return false
    return true
  }).sort((a, b) => str(b, 'created_at').localeCompare(str(a, 'created_at'))),
)
const reviewPaged = computed(() => paginate(filteredReviews.value, reviewPage.value, 20))

const focusCustomer = computed(() => {
  if (!customerFilter.value) return null
  return customers.value.find((c) => str(c, 'id') === customerFilter.value) || null
})

const mergePrimary = computed(() => customers.value.find((c) => str(c, 'id') === dlg.primaryId) || null)
const mergeDuplicate = computed(() => customers.value.find((c) => str(c, 'id') === dlg.duplicateId) || null)

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('crm-review', () => listRecords('crm-review'), (r) => (reviews.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('crm-assignment', () => listRecords('crm-assignment'), (r) => (assignments.value = r)),
      ctx.guardedLoad('crm-collaborator', () => listRecords('crm-collaborator'), (r) => (collaborators.value = r)),
      ctx.guardedLoad('crm-protection', () => listRecords('crm-protection'), (r) => (protections.value = r)),
      ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r)),
      ctx.guardedLoad('org-employee', () => listRecords('org-employee'), (r) => (employees.value = r)),
    ])
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll().then(() => {
    const focus = typeof route.query.focus === 'string' ? route.query.focus : ''
    if (focus) {
      reviewStateFilter.value = ''
      dlg.focusReviewId = focus
      tab.value = 'reviews'
    }
    const action = route.query.action
    if (action === 'transfer') openTransfer()
    if (action === 'collab') openDlg('grantCollab')
    if (action === 'merge') openMergeDialog()
  })
})

function openDlg(type: string) {
  Object.assign(dlg, {
    type,
    open: true,
    saving: false,
    error: '',
    reason: '',
    customer_id: customerFilter.value || '',
    employee_id: '',
    role: 'collaborator',
    grants: ['view', 'follow'],
    endsLocal: '',
    startsLocal: '',
  })
}

function openTransfer() {
  openDlg('transfer')
}

function customerLabel(id: unknown): string {
  const c = customers.value.find((x) => str(x, 'id') === String(id || ''))
  return c ? `${str(c, 'name')}（${str(c, 'code')}）` : String(id || '—')
}

async function submitDlg() {
  dlg.error = ''
  const kind = dlg.type
  if (!dlg.reason.trim()) {
    dlg.error = '请填写原因/依据（1~500 字）'
    return
  }
  dlg.saving = true
  try {
    if (kind === 'transfer') {
      if (!dlg.customer_id || !dlg.employee_id) throw new Error('请选择客户与接任员工')
      await ctx.runAction('customer.transfer', () =>
        crmB2Api.transferCustomer(dlg.customer_id, { employee_id: dlg.employee_id, reason: dlg.reason.trim() }, Number(focusCustomer.value?.row_version || 1)),
        { throwOnError: true },
      )
      ElMessage.success('客户转交成功（历史归属流水与合同业绩归属保留，跟进时钟不因转交重置）')
    } else if (kind === 'grantCollab') {
      if (!dlg.customer_id || !dlg.employee_id) throw new Error('请选择客户与协作员工')
      if (!dlg.grants.length) throw new Error('至少选择一个权限项 grants')
      const body: Row = { employee_id: dlg.employee_id, role: dlg.role || 'collaborator', grants: dlg.grants }
      if (dlg.endsLocal) body.ends_at = localInputToRfc3339(dlg.endsLocal)
      await ctx.runAction('customer.collaborator', () => crmB2Api.createCollaborator(dlg.customer_id, body, Number(focusCustomer.value?.row_version || 1)), {
        throwOnError: true,
      })
      ElMessage.success('已授予客户协作（不改变客户归属、不自动产生提成；协作到期自动失效）')
    } else if (kind === 'applyCollab') {
      if (!dlg.customer_id) throw new Error('请选择目标客户')
      await ctx.runAction('review.collaborationRequest', () =>
        crmB2Api.collaborationRequest({
          customer_id: dlg.customer_id,
          proposed_employee_id: dlg.employee_id || session.me?.employee_id,
          role: dlg.role || 'collaborator',
          grants: dlg.grants.length ? dlg.grants : ['view'],
          reason: dlg.reason.trim(),
        }),
        { throwOnError: true },
      )
      ElMessage.success('协作申请已提交到 crm_review（pending），等待主管裁定后才授予协作权限')
    } else if (kind === 'appeal') {
      if (!dlg.customer_id) throw new Error('请选择归属争议客户')
      await ctx.runAction('review.ownershipAppeal', () =>
        crmB2Api.ownershipAppeal({
          customer_id: dlg.customer_id,
          proposed_employee_id: dlg.employee_id || undefined,
          reason: dlg.reason.trim(),
        }),
        { throwOnError: true },
      )
      ElMessage.success('归属申诉已提交到复核队列（争议期间客户受保护不被自动回收）')
    } else if (kind === 'protect') {
      const s = localInputToRfc3339(dlg.startsLocal)
      const e = localInputToRfc3339(dlg.endsLocal)
      if (!dlg.customer_id || !s || !e || Date.parse(e) <= Date.parse(s)) throw new Error('请填写客户与有效的起止时间（截止晚于开始）')
      await ctx.runAction('customer.protect', () => crmB2Api.createProtection(dlg.customer_id, { reason: dlg.reason.trim(), starts_at: s, ends_at: e }, 1), {
        throwOnError: true,
      })
      ElMessage.success('保护期已提交（派生状态 future/active；到期后解除该项临时保护并重核默认因子，不直接自动回收）')
    }
    dlg.open = false
    await loadAll()
  } catch (err) {
    dlg.error = err instanceof Error ? err.message : String(err)
  } finally {
    dlg.saving = false
  }
}

const reviewDlg = reactive({ open: false, row: null as Row | null, act: 'approve' as 'approve' | 'reject' | 'withdraw', reason: '', error: '', saving: false })

function reviewAct(row: Row, act: 'approve' | 'reject' | 'withdraw') {
  reviewDlg.row = row
  reviewDlg.act = act
  reviewDlg.reason = ''
  reviewDlg.error = ''
  reviewDlg.open = true
}

async function submitReviewDlg() {
  const row = reviewDlg.row
  if (!row) return
  const label = reviewDlg.act === 'approve' ? '裁定通过' : reviewDlg.act === 'reject' ? '裁定拒绝' : '撤回申请'
  if (!reviewDlg.reason.trim() || reviewDlg.reason.trim().length > 500) {
    reviewDlg.error = '请填写 1~500 字的决定依据 / 原因'
    return
  }
  const actCode = reviewDlg.act === 'approve' ? 'sm0216-1-a01' : reviewDlg.act === 'reject' ? 'sm0216-1-a02' : 'sm0216-1-a03'
  reviewDlg.saving = true
  try {
    await ctx.runTransition(`review.${reviewDlg.act}`, {
  resource: 'crm-review',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => crmB2Api.reviewAction(str(row, 'id'), actCode, reviewDlg.reason.trim(), v),
  onSuccess: async () => {
        reviewDlg.open = false
        if (reviewDlg.act === 'approve' && !['delete', 'collaboration', 'ownership', 'merge'].includes(str(row, 'kind'))) {
          ElMessage.warning('复核已置 approved；服务端对该 kind 未实现迁移执行器，不将 approved 冒充业务已完成。')
        } else if (reviewDlg.act === 'approve' && str(row, 'kind') === 'merge') {
          ElMessage.success('合并复核已通过：服务端已在同一事务执行关系迁移并将重复档写入 merged_to（主档已保留）')
        } else {
          ElMessage.success(`${label}成功，复核终态不可重复裁定`)
        }
        await loadAll()
      },
  throwOnError: true,
})
  } catch (err) {
    reviewDlg.error = err instanceof Error ? err.message : String(err)
  } finally {
    reviewDlg.saving = false
  }
}

function reviewRowClass({ row }: { row: Row }): string {
  return str(row, 'id') === dlg.focusReviewId ? 'highlight-row' : ''
}

function canWithdraw(row: Row): boolean {
  // applicant_id 存 employee_id（create_review 写入 principal.employee_id）
  return Boolean(row.applicant_id && row.applicant_id === session.me?.employee_id)
}

function isSelfApplication(row: Row): boolean {
  return Boolean(row.applicant_id && row.applicant_id === session.me?.employee_id)
}

// ---------------- 客户合并申请（API-02-010，POST /customers/{id}/merge-requests） ----------------

const mergeEvidenceIds = ref('')
const mergeSubmitError = ref('')

function openMergeDialog() {
  Object.assign(dlg, {
    type: 'mergePreview',
    open: true,
    saving: false,
    error: '',
    primaryId: dlg.primaryId || customerFilter.value || '',
    duplicateId: '',
  })
  mergeEvidenceIds.value = ''
  mergeSubmitError.value = ''
  tab.value = 'reviews'
}

async function submitMergeRequest() {
  mergeSubmitError.value = ''
  if (!dlg.primaryId || !dlg.duplicateId || dlg.primaryId === dlg.duplicateId) {
    mergeSubmitError.value = '请选择不同的主档与重复档客户（master_id ≠ duplicate_id）'
    return
  }
  const evList = mergeEvidenceIds.value.split(/[\s,，]+/).map((s) => s.trim()).filter(Boolean)
  for (const e of evList) {
    if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(e)) {
      mergeSubmitError.value = `evidence_id「${e}」不是合法 UUID`
      return
    }
  }
  const fieldChoices: Row = { ...mergeChoiceSource }
  dlg.saving = true
  try {
    await ctx.runAction('crmMerge.submit', () =>
      crmB2Api.customerMergeRequest(dlg.primaryId, {
        duplicate_id: dlg.duplicateId,
        field_choices: fieldChoices,
        ...(evList.length ? { evidence_ids: evList } : {}),
      }), {
        throwOnError: true,
        onSuccess: async (res) => {
          dlg.open = false
          ElMessage.success(`客户合并申请已登记（review_id=${str(res, 'review_id')}，state=pending）；审批前不迁移任何关系，须由非申请人的主管裁定通过后执行合并`)
          reviewStateFilter.value = 'pending'
          await loadAll()
        },
      })
  } catch (err) {
    mergeSubmitError.value = err instanceof Error ? err.message : String(err)
  } finally {
    dlg.saving = false
  }
}

// ---------------- 撤销业务协作（SM0217-1 A04/A05） ----------------

const revokeDlg = reactive({ open: false, row: null as Row | null, act: '', reason: '', saving: false, error: '' })

function startRevokeCollab(row: Row) {
  const term = deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now())
  const act = term === 'future' ? 'sm0217-1-a04' : 'sm0217-1-a05'
  Object.assign(revokeDlg, { open: true, row, act, reason: '提前终止业务协作授权（撤回协作可见与协作权限）', saving: false, error: '' })
}

async function submitRevokeCollab() {
  if (!revokeDlg.row || !revokeDlg.reason.trim()) return
  const row = revokeDlg.row
  revokeDlg.saving = true
  try {
    await ctx.runTransition('collaborator.revoke', {
  resource: 'crm-collaborator',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => crmB2Api.collaboratorAction(str(row, 'id'), revokeDlg.act, revokeDlg.reason.trim(), v),
  onSuccess: async () => {
        revokeDlg.open = false
        ElMessage.success('协作关系已撤销（revoked_at 已写入，派生状态变为 revoked，立即失去协作访问）')
        await loadAll()
      },
  throwOnError: true,
})
  } catch (err) {
    revokeDlg.error = err instanceof Error ? err.message : String(err)
  } finally {
    revokeDlg.saving = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="归属与重复客户处理" ui-code="UI-02-07" description="主管直授与员工申请严格分开；复核终态不可重复裁定；归属变更不自动改写已生效合同的历史业绩归属">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 归属与重复客户处理</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="customer.transfer" label="转交客户" plain @click="openTransfer" />
        <ActionButton rule-id="review.collaborationRequest" label="员工申请协作" plain @click="openDlg('applyCollab')" />
        <ActionButton rule-id="review.ownershipAppeal" label="员工归属申诉" plain @click="openDlg('appeal')" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G13']" />

    <div class="panel">
      <el-tabs v-model="tab">
        <!-- 复核列表 -->
        <el-tab-pane label="复核裁定队列（crm_review）" name="reviews">
          <div class="query-bar">
            <el-select v-model="reviewStateFilter" clearable placeholder="全部复核状态" class="small" style="width: 170px" @change="reviewPage = 1">
              <el-option label="pending 待裁定" value="pending" />
              <el-option label="approved 已通过" value="approved" />
              <el-option label="rejected 已拒绝" value="rejected" />
              <el-option label="withdrawn 已撤回" value="withdrawn" />
            </el-select>
            <el-select v-model="customerFilter" clearable filterable placeholder="按客户筛选" class="small" style="width: 220px" @change="reviewPage = 1">
              <el-option v-for="c in customers" :key="str(c, 'id')" :label="str(c, 'name')" :value="str(c, 'id')" />
            </el-select>
            <ActionButton rule-id="crmMerge.submit" label="发起客户合并申请" size="small" type="primary" plain test-id="open-merge-dialog-btn" @click="openMergeDialog" />
            <span class="muted" style="font-size: 12px">超时升级主管但绝不自动通过；三出口（approved/rejected/withdrawn）均终态。</span>
          </div>

          <el-table :data="reviewPaged.items" size="small" row-key="id" highlight-current-row :row-class-name="reviewRowClass" data-test="review-list-table">
            <el-table-column label="类型 kind" width="125"><template #default="{ row }"><el-tag size="small">{{ enumLabel(row.kind) }}</el-tag></template></el-table-column>
            <el-table-column label="状态" width="105"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
            <el-table-column label="目标客户/线索" min-width="170">
              <template #default="{ row }">{{ row.customer_id ? customerLabel(row.customer_id) : `线索 ${str(row, 'lead_id').slice(0, 8)}…` }}</template>
            </el-table-column>
            <el-table-column label="申请原因 / 建议归属" min-width="240">
              <template #default="{ row }">
                <div v-if="row.kind === 'merge'">合并申请：将重复档 <span class="mono">{{ str(row.evidence, 'duplicate_id').slice(0, 8) }}…</span> 合入本客户（字段偏好已存 evidence）</div>
                <div v-else>{{ row.evidence?.reason || '—' }}</div>
                <div class="muted" style="font-size: 11px">申请人 employee_id: <span class="mono">{{ row.applicant_id || '—' }}</span></div>
                <div v-if="row.decision" class="text-danger" style="font-size: 12px">裁定依据：{{ row.decision }}</div>
              </template>
            </el-table-column>
            <el-table-column label="创建时间" width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'created_at')) }}</template></el-table-column>
            <el-table-column label="裁定 / 撤回操作" width="320" fixed="right">
              <template #default="{ row }">
                <div v-if="str(row, 'state') === 'pending'" class="actions-row" style="gap: 4px">
                  <ActionButton rule-id="review.approve" label="裁定通过" size="small" :disabled-reason="isSelfApplication(row) ? '申请人不得裁定本人申请（服务端 403，已按归属预拦截）' : ''" @click="reviewAct(row, 'approve')" />
                  <ActionButton rule-id="review.reject" label="拒绝" size="small" type="danger" plain :disabled-reason="isSelfApplication(row) ? '申请人不得裁定本人申请（服务端 403，已按归属预拦截）' : ''" @click="reviewAct(row, 'reject')" />
                  <el-button v-if="canWithdraw(row)" size="small" link :disabled="!ctx.canDo('review.withdraw')" :title="ctx.canDo('review.withdraw') ? '仅申请人本人撤回（服务端按角色与归属复核）' : '当前账号无撤回动作权限点（me.permissions 不含）'" @click="reviewAct(row, 'withdraw')">撤回本人申请</el-button>
                </div>
                <span v-else class="muted" style="font-size: 12px">已终态（三按钮隐藏，禁止重复裁定） · {{ formatDateTime(str(row, 'handled_at')) }}</span>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock v-if="!reviewPaged.items.length" description="当前筛选下暂无复核单（申请人可查看本人申请，主管按 all_authorized 查看全量）" :filter-empty="Boolean(reviewStateFilter || customerFilter)" @clear="reviewStateFilter = ''; customerFilter = ''" />
          <div v-if="filteredReviews.length" class="pager-bar">
            <el-pagination v-model:current-page="reviewPage" :page-size="20" :total="filteredReviews.length" layout="total, prev, pager, next" />
          </div>
        </el-tab-pane>

        <!-- 归属时间线 -->
        <el-tab-pane label="归属时间线（crm_assignment）" name="assignments">
          <el-table :data="assignments.slice().sort((a, b) => str(b, 'effective_at').localeCompare(str(a, 'effective_at')))" size="small" row-key="id">
            <el-table-column label="生效时间" width="165"><template #default="{ row }">{{ formatDateTime(str(row, 'effective_at')) }}</template></el-table-column>
            <el-table-column label="动作" width="95"><template #default="{ row }">{{ enumLabel(row.action) }}</template></el-table-column>
            <el-table-column label="业务对象" min-width="150"><template #default="{ row }">{{ row.customer_id ? customerLabel(row.customer_id) : `线索 ${str(row, 'lead_id').slice(0, 8)}…` }}</template></el-table-column>
            <el-table-column label="原负责人 → 新负责人" min-width="220"><template #default="{ row }"><span class="mono">{{ str(row, 'prior_owner').slice(0, 8) || '无' }} → {{ str(row, 'new_owner').slice(0, 8) || '无' }}</span></template></el-table-column>
            <el-table-column prop="reason" label="原因" min-width="180" />
          </el-table>
          <p class="muted" style="font-size: 12px">归属变更仅改变当前业务归属与可见数据范围，不自动改变已生效合同的历史业绩归属与提成。</p>
        </el-tab-pane>

        <!-- 协作与保护 -->
        <el-tab-pane label="协作与保护期" name="collab">
          <div class="actions-row" style="margin-bottom: 12px">
            <ActionButton rule-id="customer.collaborator" label="主管直授协作（API-02-011）" @click="openDlg('grantCollab')" />
            <el-button type="primary" plain @click="openDlg('applyCollab')">员工协作申请（进复核审批）</el-button>
            <ActionButton rule-id="customer.protect" label="申请保护期" plain @click="openDlg('protect')" />
          </div>

          <h4>协作列表（派生 term：future / active / expired / revoked；SM0217-1 撤销协作已挂载）</h4>
          <el-table :data="collaborators" size="small" border data-test="collaborators-table">
            <el-table-column label="客户" min-width="170"><template #default="{ row }">{{ customerLabel(row.customer_id) }}</template></el-table-column>
            <el-table-column label="协作员工" min-width="150"><template #default="{ row }"><span class="mono">{{ str(row, 'employee_id').slice(0, 12) }}…</span></template></el-table-column>
            <el-table-column prop="role" label="职责" width="120" />
            <el-table-column label="权限项 grants" min-width="150"><template #default="{ row }">{{ Array.isArray(row.grants) ? row.grants.join(',') : '—' }}</template></el-table-column>
            <el-table-column label="有效期至" width="165"><template #default="{ row }">{{ row.ends_at ? formatDateTime(str(row, 'ends_at')) : '长期有效（直至撤销）' }}</template></el-table-column>
            <el-table-column label="派生状态" width="115"><template #default="{ row }"><StatusPill :value="deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now())" :label="enumLabel(deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now()))" /></template></el-table-column>
            <el-table-column label="操作" width="150" fixed="right">
              <template #default="{ row }">
                <ActionButton
                  rule-id="collaborator.revoke"
                  label="撤销协作"
                  type="danger"
                  plain
                  size="small"
                  :disabled-reason="['revoked', 'expired'].includes(deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now())) ? '协作已撤销或已到期，不可撤销' : ''"
                  :test-id="`revoke-collab-${row.id}`"
                  @click="startRevokeCollab(row)"
                />
              </template>
            </el-table-column>
          </el-table>

          <h4 style="margin-top: 18px">保护期列表（SM0215-1 派生状态）</h4>
          <el-table :data="protections" size="small" border>
            <el-table-column label="客户/线索" min-width="170"><template #default="{ row }">{{ row.customer_id ? customerLabel(row.customer_id) : `线索 ${str(row, 'lead_id').slice(0, 8)}…` }}</template></el-table-column>
            <el-table-column prop="reason" label="原因" min-width="180" />
            <el-table-column label="起止时间" min-width="210"><template #default="{ row }">{{ formatDateTime(str(row, 'starts_at')) }} ~ {{ formatDateTime(str(row, 'ends_at')) }}</template></el-table-column>
            <el-table-column label="派生状态" width="115"><template #default="{ row }"><StatusPill :value="deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now())" :label="enumLabel(deriveTermState(row.starts_at, row.ends_at, row.revoked_at, Date.now()))" /></template></el-table-column>
          </el-table>
        </el-tab-pane>
      </el-tabs>
    </div>

    <!-- 通用申请/转交/直授弹窗 -->
    <el-dialog v-model="dlg.open" :title="dlg.type === 'transfer' ? '转交客户（API-02-023，主管专属）' : dlg.type === 'grantCollab' ? '主管授予协作（API-02-011，非员工申请审批）' : dlg.type === 'applyCollab' ? '员工协作申请（进入 crm_review 待裁定）' : dlg.type === 'appeal' ? '员工归属申诉（进入 crm_review 待裁定）' : '申请客户保护（API-02-012）'" width="580px" data-test="ownership-action-dialog">
      <div v-if="dlg.error" class="field-error-msg" role="alert">{{ dlg.error }}</div>
      <el-alert v-if="dlg.type === 'grantCollab'" type="warning" :closable="false" show-icon title="主管直授 vs 员工申请" description="本接口为主管主动授予，立即生效但不改变客户归属、不自动产生提成。普通员工撞单请用「员工协作申请」接口走复核流程。" style="margin-bottom: 12px" />
      <el-form label-position="top" @submit.prevent="submitDlg">
        <el-form-item label="目标客户" required>
          <el-select v-model="dlg.customer_id" filterable style="width: 100%">
            <el-option v-for="c in customers.filter((x) => !x.deleted_at)" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'name')}（${enumLabel(c.ownership)}）`" />
          </el-select>
        </el-form-item>
        <el-form-item v-if="dlg.type !== 'protect'" :label="dlg.type === 'ownershipAppeal' || dlg.type === 'appeal' ? '建议归属员工 employee_id（可选）' : '目标 / 协作员工 employee_id'" :required="dlg.type === 'transfer' || dlg.type === 'grantCollab'">
          <el-select v-model="dlg.employee_id" filterable allow-create clearable style="width: 100%">
            <el-option v-for="e in employees" :key="str(e, 'id')" :value="str(e, 'id')" :label="`${str(e, 'name') || str(e, 'staff_no')}（${str(e, 'staff_no')}）`" />
          </el-select>
        </el-form-item>
        <template v-if="dlg.type === 'grantCollab' || dlg.type === 'applyCollab'">
          <el-form-item label="职责角色 role（≤32）"><el-input v-model="dlg.role" maxlength="32" /></el-form-item>
          <el-form-item label="权限项 grants（仅限当前操作者自身可授范围，超限服务端 422 拒绝）">
            <el-checkbox-group v-model="dlg.grants"><el-checkbox v-for="g in GRANT_OPTIONS" :key="g.value" :value="g.value">{{ g.label }}</el-checkbox></el-checkbox-group>
          </el-form-item>
          <el-form-item v-if="dlg.type === 'grantCollab'" label="协作有效期至 ends_at（可选，到期自动失效）"><el-date-picker v-model="dlg.endsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" /></el-form-item>
        </template>
        <template v-if="dlg.type === 'protect'">
          <el-form-item label="开始时间 starts_at"><el-date-picker v-model="dlg.startsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" placeholder="留空或当前时间" /></el-form-item>
          <el-form-item label="截止时间 ends_at" required><el-date-picker v-model="dlg.endsLocal" type="datetime" value-format="YYYY-MM-DDTHH:mm" style="width: 100%" /></el-form-item>
        </template>
        <el-form-item label="原因 / 申请说明（1~500 字）" required><el-input v-model="dlg.reason" type="textarea" :rows="3" maxlength="500" show-word-limit data-test="ownership-reason" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="dlg.saving" @click="dlg.open = false">取消</el-button>
        <el-button type="primary" :loading="dlg.saving" data-test="submit-ownership-btn" @click="submitDlg">提交</el-button>
      </template>
    </el-dialog>

    <!-- 复核裁定原因弹窗 -->
    <el-dialog v-model="reviewDlg.open" :title="`复核${reviewDlg.act === 'approve' ? '裁定通过' : reviewDlg.act === 'reject' ? '裁定拒绝' : '撤回申请'}（SM0216-1）`" width="520px" data-test="review-decision-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-alert v-if="reviewDlg.act === 'approve'" type="info" :closable="false" show-icon title="裁定生效说明（申请人不可自批）" description="approve 对 kind=delete 写客户 deleted_at；对 collaboration 新增协作关系；对 ownership 变更负责人；对 merge 在同一事务执行客户关系迁移并将重复档写 merged_to。申请人不得裁定本人申请（服务端 403）；终态后按钮隐藏。" style="margin-bottom: 12px" />
      <div v-if="reviewDlg.error" class="field-error-msg" role="alert">{{ reviewDlg.error }}</div>
      <el-input v-model="reviewDlg.reason" type="textarea" :rows="3" maxlength="500" show-word-limit placeholder="填写决定依据 / 原因（1~500 字，写入 decision 与审计）" data-test="review-reason-input" />
      <template #footer>
        <el-button @click="reviewDlg.open = false">取消</el-button>
        <el-button type="primary" :loading="reviewDlg.saving" :disabled="!reviewDlg.reason.trim()" data-test="submit-review-decision" @click="submitReviewDlg">确认提交</el-button>
      </template>
    </el-dialog>

    <!-- 客户合并比对与真实提交申请（API-02-010） -->
    <el-dialog
      :model-value="dlg.type === 'mergePreview' && dlg.open"
      title="客户合并比对与申请（API-02-010 POST /customers/{id}/merge-requests）"
      width="880px"
      style="max-width: calc(100vw - 32px)"
      data-test="merge-request-dialog"
      @update:model-value="(v: boolean) => { if (!v) dlg.open = false }"
    >
      <template v-if="dlg.open">
        <el-alert type="info" :closable="false" show-icon title="先申请、后复核、同事务迁移" description="提交后创建 crm_review(kind=merge, state=pending)，审批前绝不迁移任何关系。由非申请人主管裁定通过时服务端调用 execute_customer_merge：迁移联系人关系/标签/协作/商机/报价/跟进/演示/保护等并将重复档写 merged_to。注意：field_choices 当前作为偏好存入 evidence，服务端不改写主档 name/industry 等基础列。" style="margin-bottom: 12px" />
        <div v-if="mergeSubmitError || dlg.error" class="field-error-msg" role="alert" data-test="merge-request-error">{{ mergeSubmitError || dlg.error }}</div>
        <div class="actions-row" style="margin-bottom: 12px">
          <el-select v-model="dlg.primaryId" filterable placeholder="选择主档客户（合并后保留）" style="width: 320px" data-test="merge-primary-select"><el-option v-for="c in customers.filter((x) => !x.merged_to && !x.deleted_at)" :key="str(c, 'id')" :value="str(c, 'id')" :label="`主档：${str(c, 'name')}`" /></el-select>
          <el-select v-model="dlg.duplicateId" filterable placeholder="选择重复档客户（不得与主档相同）" style="width: 320px" data-test="merge-duplicate-select"><el-option v-for="c in customers.filter((x) => str(x, 'id') !== dlg.primaryId && !x.merged_to && !x.deleted_at)" :key="str(c, 'id')" :value="str(c, 'id')" :label="`重复档：${str(c, 'name')}`" /></el-select>
        </div>
        <el-table v-if="mergePrimary && mergeDuplicate" :data="['name', 'industry', 'region', 'scale'].map((k) => ({ key: k }))" size="small" border>
          <el-table-column prop="key" label="字段" width="110" />
          <el-table-column label="主档当前值" min-width="180"><template #default="{ row }">{{ str(mergePrimary, row.key) || '—' }}</template></el-table-column>
          <el-table-column label="重复档当前值" min-width="180"><template #default="{ row }">{{ str(mergeDuplicate, row.key) || '—' }}</template></el-table-column>
          <el-table-column label="字段偏好记录（写入 field_choices）" width="230">
            <template #default="{ row }">
              <el-radio-group v-model="mergeChoiceSource[row.key]" size="small"><el-radio-button value="primary">主档</el-radio-button><el-radio-button value="duplicate">重复档</el-radio-button></el-radio-group>
            </template>
          </el-table-column>
        </el-table>
        <el-form label-position="top" style="margin-top: 12px" @submit.prevent="submitMergeRequest">
          <el-form-item label="证据文件 evidence_ids（可选，UUID 逗号分隔）"><el-input v-model="mergeEvidenceIds" class="mono" data-test="merge-evidence-input" /></el-form-item>
        </el-form>
      </template>
      <template #footer>
        <el-button @click="dlg.open = false">关闭</el-button>
        <ActionButton rule-id="crmMerge.submit" label="提交客户合并申请" type="primary" :loading="dlg.saving" test-id="submit-merge-request-btn" @click="submitMergeRequest" />
      </template>
    </el-dialog>

    <!-- 撤销协作原因弹窗（SM0217-1） -->
    <el-dialog v-model="revokeDlg.open" title="撤销业务协作（SM0217-1）" width="500px" data-test="revoke-collab-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <div v-if="revokeDlg.error" class="field-error-msg" role="alert">{{ revokeDlg.error }}</div>
      <el-input v-model="revokeDlg.reason" type="textarea" :rows="3" maxlength="500" data-test="revoke-collab-reason" />
      <template #footer>
        <el-button @click="revokeDlg.open = false">取消</el-button>
        <el-button type="danger" :loading="revokeDlg.saving" :disabled="!revokeDlg.reason.trim()" data-test="submit-revoke-collab" @click="submitRevokeCollab">确认撤销协作</el-button>
      </template>
    </el-dialog>

  </div>
</template>

<style scoped>
:deep(.highlight-row td) {
  background: #fff8e6 !important;
}
</style>
