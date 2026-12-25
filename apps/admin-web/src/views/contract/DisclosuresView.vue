<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { useSessionStore } from '@/stores/session'
import { useB3Context } from '@/composables/b3Context'
import { ctApi } from '@/lib/apiB3'
import { str, type Row } from '@/lib/b2Types'
import {
  DEFERRED_FEATURES,
  DISCLOSURE_SCOPES,
  FORBIDDEN_DISCLOSURE_SCOPES,
  TBD_49_REVOKE_REASON,
  b3Tone,
  buildDisclosureBody,
  describeB3Error,
  errText,
  disclosureAccessLabel,
  moneyOrMasked,
  versionLabel,
} from '@/lib/b3Logic'

const session = useSessionStore()
const ctx = useB3Context()
const route = useRoute()

const filters = reactive({ versionId: '', memberId: '' })
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const denied = ref(false)

const eligibleVersions = ref<Row[]>([])
const grantVersionId = ref('')
const grantMemberId = ref('')
const grantScopes = ref<string[]>(['body', 'signature', 'amount'])
const grantError = ref('')
const granting = ref(false)

const selectedId = ref('')
const detail = ref<Row | null>(null)
const detailError = ref('')
const detailForbidden = ref('')
const detailLoading = ref(false)
const previewVersion = ref<Row | null>(null)
const previewContract = ref<Row | null>(null)
const previewFiles = ref<string[]>([])

const canGrant = () => ctx.canDo('ct.disclosure.create')
const canReadDetail = () => session.can('API-03-056')

const detailScope = computed<string[]>(() => {
  const s = detail.value?.scope
  return Array.isArray(s) ? s.map(String) : []
})

const previewAmount = computed(() => {
  const allowed = detailScope.value.includes('amount') || detailScope.value.includes('payment_nodes')
  if (!allowed || !previewVersion.value) return '—（scope 未包含 amount/payment_nodes）'
  return moneyOrMasked(previewVersion.value.fixed_amount)
})

const previewTerms = computed<Row[]>(() => {
  if (!detailScope.value.includes('payment_nodes') || !previewVersion.value) return []
  const raw = previewVersion.value.payment_terms
  return Array.isArray(raw) ? raw.map((t) => (t && typeof t === 'object' ? (t as Row) : {})) : []
})

const hasPreviewContent = computed(() => {
  if (!detail.value) return false
  return Boolean(previewVersion.value) || previewFiles.value.length > 0
})

function queryOf(cursor?: string | null): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 20 }
  if (filters.versionId.trim()) q.version_id = filters.versionId.trim()
  if (filters.memberId.trim()) q.member_id = filters.memberId.trim()
  if (cursor) q.cursor = cursor
  return q
}

async function load(reset = true) {
  if (!session.can('API-03-044')) {
    denied.value = true
    items.value = []
    return
  }
  denied.value = false
  loading.value = true
  listError.value = null
  try {
    const res = await ctApi.listDisclosures(queryOf(reset ? null : nextCursor.value))
    const enriched = await Promise.all(res.items.map((d) => ctApi.getDisclosure(str(d, 'id')).catch(() => d)))
    items.value = reset ? enriched : [...items.value, ...enriched]
    hasMore.value = res.hasMore
    nextCursor.value = res.nextCursor
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    if (reset) items.value = []
  } finally {
    loading.value = false
  }
}

async function loadMore() {
  if (!hasMore.value || loading.value) return
  await load(false)
}

function resetFilters() {
  filters.versionId = ''
  filters.memberId = ''
  void load(true)
}

async function loadEligibleVersions() {
  try {
    const res = await ctApi.listVersions({ limit: 50 })
    eligibleVersions.value = res.items.filter((v) => ['locked', 'active'].includes(str(v, 'state')))
    if (!grantVersionId.value && eligibleVersions.value.length) {
      grantVersionId.value = str(eligibleVersions.value[0], 'id')
    }
  } catch {
    eligibleVersions.value = []
  }
}

async function grant() {
  grantError.value = ''
  if (!canGrant()) {
    ElMessage.warning('当前账号缺少 API-03-007（开放合同资料）权限点。')
    return
  }
  const vid = grantVersionId.value.trim()
  if (!vid) {
    grantError.value = '请选择可披露的正式版本（locked/active）'
    return
  }
  const built = buildDisclosureBody({ memberId: grantMemberId.value, scopes: grantScopes.value })
  if (!built.ok) {
    grantError.value = built.error || '表单校验未通过'
    return
  }
  granting.value = true
  try {
    const v = await ctApi.getVersion(vid)
    if (!['locked', 'active'].includes(str(v, 'state'))) {
      grantError.value = `仅正式版本可向客户开放（当前：${versionLabel(v.state)}；服务端返回 422 03_007_DISCLOSURE）。`
      return
    }
    const res = await ctx.runWrite<Row>({
      ruleId: 'ct.disclosure.create',
      resource: 'ct-version',
      id: vid,
      row: v,
      localBody: { state: v.state, revision: v.revision },
      send: (version) => ctApi.createDisclosure(vid, built.body, version),
      successText: '已开放合同资料（SM0310-1 初态 granted；客户按 scope 只读查阅）',
      throwOnError: true,
    })
    await load(true)
    const did = res ? str(res, 'disclosure_id') : ''
    if (did) await openDetail(did)
  } catch (err) {
    grantError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    granting.value = false
  }
}

async function openDetail(id: string) {
  detailError.value = ''
  detailForbidden.value = ''
  previewVersion.value = null
  previewContract.value = null
  previewFiles.value = []
  if (!canReadDetail()) {
    detailForbidden.value = '当前账号缺少 API-03-056（开放记录详情读取），不发起详情请求。'
    detail.value = null
    return
  }
  selectedId.value = id
  detailLoading.value = true
  try {
    const d = await ctApi.getDisclosure(id)
    detail.value = d
    const vid = str(d, 'version_id')
    if (!vid) return
    const [v, signs] = await Promise.all([
      ctApi.getVersion(vid).catch(() => null),
      ctApi.listSigns({ version_id: vid, status: 'signed', limit: 20 }).catch(() => ({ items: [] as Row[] })),
    ])
    previewVersion.value = v
    if (v) {
      previewContract.value = await ctApi.getContract(str(v, 'contract_id')).catch(() => null)
      const files: string[] = []
      if (v.signed_file_id && (detailScope.value.includes('signature') || detailScope.value.includes('attachments'))) {
        files.push(String(v.signed_file_id))
      }
      if (detailScope.value.includes('signature') || detailScope.value.includes('attachments')) {
        for (const s of signs.items) {
          const sDetail = await ctApi.getSign(str(s, 'id')).catch(() => s)
          const eid = str(sDetail, 'evidence_id')
          if (eid && !files.includes(eid)) files.push(eid)
        }
      }
      previewFiles.value = files
    }
  } catch (err) {
    detail.value = null
    detailError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    detailLoading.value = false
  }
}

function toggleScope(value: string) {
  if (grantScopes.value.includes(value)) grantScopes.value = grantScopes.value.filter((s) => s !== value)
  else grantScopes.value = [...grantScopes.value, value]
}

onMounted(async () => {
  if (typeof route.query.version_id === 'string') grantVersionId.value = route.query.version_id
  if (typeof route.query.contract_id === 'string') {
    try {
      const vRes = await ctApi.listVersions({ contract_id: route.query.contract_id, limit: 50 })
      const elig = vRes.items.filter((v) => ['locked', 'active'].includes(str(v, 'state')))
      if (!grantVersionId.value && elig.length) grantVersionId.value = str(elig[0], 'id')
    } catch {
      // 忽略，由主列表错误展示
    }
  }
  await loadEligibleVersions()
  await load(true)
})
</script>

<template>
  <div class="b3-page">
    <PageHeader
      title="客户资料开放"
      ui-code="UI-03-06"
      description="左侧可披露版本、成员选择、对客预览；scope 白名单与开放记录（收回/有效期按 TBD-49 禁用）"
      extra-meta="REQ-03-1.5 / API-03-007/044/047/056"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="disc-denied" title="当前账号无客户开放记录访问权限（API-03-044），未发起任何业务请求。" />

    <el-row :gutter="12">
      <el-col :xs="24" :lg="9">
        <el-card shadow="never" style="margin-bottom: 12px" data-test="disc-grant-card">
          <template #header><strong>开放合同资料（API-03-007）</strong></template>
          <el-alert v-if="grantError" type="error" :closable="false" show-icon :title="grantError" style="margin-bottom: 10px" data-test="disc-grant-error" />
          <el-form label-position="top">
            <el-form-item label="可披露版本（仅 locked/active；无则提示暂无可披露的正式版本）" required>
              <el-select v-model="grantVersionId" placeholder="选择已锁定/生效版本" data-test="disc-grant-version" style="width: 100%" filterable allow-create>
                <el-option
                  v-for="v in eligibleVersions"
                  :key="String(v.id)"
                  :label="`第 ${v.revision} 版 · ${versionLabel(v.state)} · 合同 ${String(v.contract_id).slice(0, 8)}…`"
                  :value="String(v.id)"
                />
              </el-select>
              <div v-if="!eligibleVersions.length" class="muted" style="font-size: 12px; margin-top: 6px" data-test="disc-no-version">暂无可披露的正式版本</div>
            </el-form-item>
            <el-form-item label="客户成员 member_id（须属签约客户有效成员 iam_member active）" required>
              <el-input v-model="grantMemberId" class="mono" placeholder="iam_member UUID" data-test="disc-grant-member" />
              <div class="muted" style="font-size: 12px; margin-top: 6px">
                该客户暂无可选成员时请先开通/邀请账号；跨企业或已停用成员服务端拒绝（422 03_007_DISCLOSURE）。
              </div>
            </el-form-item>
            <el-form-item label="可见范围 scope（白名单多选，至少 1 项）" required>
              <div class="b3-scope-grid">
                <el-checkbox
                  v-for="s in DISCLOSURE_SCOPES"
                  :key="s.value"
                  :model-value="grantScopes.includes(s.value)"
                  :disabled="!canGrant()"
                  :data-test="`disc-scope-${s.value}`"
                  @change="toggleScope(s.value)"
                >
                  {{ s.label }}
                </el-checkbox>
              </div>
            </el-form-item>
            <el-form-item label="禁止项（服务端 422 03_007_DISCLOSURE）">
              <el-tag v-for="f in FORBIDDEN_DISCLOSURE_SCOPES" :key="f" type="danger" effect="plain" style="margin-right: 6px">{{ f }} 禁止</el-tag>
              <div class="muted" style="font-size: 12px; margin-top: 6px">不开放成本、底价、审批意见、提成、内部备注；文件须 sys_file ready（TBD-42）。</div>
            </el-form-item>
            <el-button type="primary" :loading="granting" :disabled="!canGrant()" data-test="disc-grant" @click="grant">开放合同资料</el-button>
            <p class="muted" style="font-size: 12px; margin-top: 8px">
              收回接口未开放（TBD-49）：无法在本页收回，按钮保留禁用并紧邻说明；有效期字段缺失，列表/详情不显示到期时间。
            </p>
            <el-button size="small" disabled data-test="disc-revoke-disabled">收回开放资料（未开放：TBD-49）</el-button>
            <div class="b3-inline-reason" data-test="disc-tbd49-note" style="margin-top: 6px">{{ TBD_49_REVOKE_REASON }}</div>
          </el-form>
        </el-card>
      </el-col>

      <el-col :xs="24" :lg="15">
        <el-card shadow="never" style="margin-bottom: 12px">
          <div class="b3-filters">
            <el-input v-model="filters.versionId" placeholder="版本 version_id" class="mono" data-test="disc-filter-version" style="width: 240px" />
            <el-input v-model="filters.memberId" placeholder="成员 member_id" class="mono" data-test="disc-filter-member" style="width: 240px" />
            <el-button type="primary" data-test="disc-search" @click="load(true)">查询</el-button>
            <el-button data-test="disc-reset" @click="resetFilters">重置筛选</el-button>
          </div>
        </el-card>

        <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

        <el-alert v-if="listError" type="error" :closable="false" show-icon :title="errText(listError)" style="margin-bottom: 12px" data-test="disc-list-error" />

        <el-card shadow="never" style="margin-bottom: 12px">
          <template #header><strong>开放记录（API-03-044/056）</strong></template>
          <el-table v-loading="loading" :data="items" size="small" border data-test="disc-table">
            <el-table-column label="版本" min-width="160"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.version_id }}</span></template></el-table-column>
            <el-table-column label="客户成员" min-width="160"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.member_id }}</span></template></el-table-column>
            <el-table-column label="状态" width="140">
              <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.revoked_at ? 'void' : 'granted')">{{ disclosureAccessLabel(row) }}</el-tag></template>
            </el-table-column>
            <el-table-column prop="updated_at" label="更新时间" min-width="170" />
            <el-table-column label="操作" width="110">
              <template #default="{ row }">
                <el-button v-if="canReadDetail()" size="small" type="primary" link :data-test="`disc-open-${row.id}`" @click="openDetail(row.id)">查看详情</el-button>
              </template>
            </el-table-column>
          </el-table>
          <EmptyBlock
            v-if="loadedOnce && !items.length && !loading"
            :filter-empty="Boolean(filters.versionId || filters.memberId)"
            description="暂无开放记录"
            @clear="resetFilters"
          />
          <div v-if="hasMore" style="margin-top: 10px; text-align: center">
            <el-button :loading="loading" data-test="disc-load-more" @click="loadMore">加载更多</el-button>
          </div>
        </el-card>

        <el-alert v-if="detailForbidden" type="warning" :closable="false" show-icon :title="detailForbidden" data-test="disc-detail-forbidden" style="margin-bottom: 12px" />

        <el-card v-if="detail || detailError" v-loading="detailLoading" shadow="never" data-test="disc-detail-card">
          <template #header>
            <div class="actions-row" style="justify-content: space-between">
              <strong>开放详情与对客预览（API-03-056）</strong>
              <el-button size="small" text @click="detail = null">关闭详情</el-button>
            </div>
          </template>
          <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="disc-detail-error" />
          <template v-else-if="detail">
            <el-descriptions :column="2" size="small" border>
              <el-descriptions-item label="开放状态"><span data-test="disc-detail-status">{{ disclosureAccessLabel(detail) }}</span></el-descriptions-item>
              <el-descriptions-item label="客户成员"><span class="mono" data-test="disc-detail-member">{{ detail.member_id }}</span></el-descriptions-item>
              <el-descriptions-item label="版本"><span class="mono">{{ detail.version_id }}</span></el-descriptions-item>
              <el-descriptions-item label="授权时间 granted_at"><span data-test="disc-detail-granted">{{ detail.granted_at || '—' }}</span></el-descriptions-item>
              <el-descriptions-item label="撤销时间 revoked_at"><span data-test="disc-detail-revoked">{{ detail.revoked_at || '—（未撤销）' }}</span></el-descriptions-item>
              <el-descriptions-item label="授权人 granted_by"><span class="mono">{{ detail.granted_by || '—' }}</span></el-descriptions-item>
              <el-descriptions-item label="可见范围 scope" :span="2"><span class="mono" data-test="disc-detail-scope">{{ detailScope.join(', ') || '—' }}</span></el-descriptions-item>
              <el-descriptions-item label="有效期 expires_at" :span="2"><span data-test="disc-detail-expiry">—（有效期字段未定义 TBD-49）</span></el-descriptions-item>
            </el-descriptions>

            <div class="actions-row" style="margin-top: 10px">
              <el-button size="small" disabled data-test="disc-revoke-detail-disabled">收回（TBD-49 未开放）</el-button>
              <span class="b3-inline-reason">{{ TBD_49_REVOKE_REASON }}</span>
            </div>

            <h3 class="b3-h3">对客预览（白名单投影，不含内部成本/审批意见/提成/内部备注）</h3>
            <div v-if="!hasPreviewContent" class="muted" data-test="disc-preview-empty">暂无可预览内容</div>
            <div v-else class="b3-preview-box" data-test="disc-preview">
              <div><span class="muted">合同：</span><strong data-test="disc-preview-title">{{ previewContract ? `${previewContract.contract_no} · ${previewContract.title}` : '—' }}</strong></div>
              <div><span class="muted">版本：</span>第 {{ previewVersion?.revision }} 版 · {{ versionLabel(previewVersion?.state) }}</div>
              <div><span class="muted">可见金额：</span><span class="mono" data-test="disc-preview-amount">{{ previewAmount }}</span></div>
              <div v-if="previewTerms.length" style="margin-top: 6px">
                <div class="muted">收款节点约定（仅 payment_nodes 范围）：</div>
                <el-table :data="previewTerms" size="small" border data-test="disc-preview-terms" style="margin-top: 4px">
                  <el-table-column prop="installment" label="期次" width="70" />
                  <el-table-column label="金额" min-width="110"><template #default="{ row }"><span class="mono">{{ moneyOrMasked(row.amount) }}</span></template></el-table-column>
                  <el-table-column prop="trigger" label="触发" min-width="90" />
                  <el-table-column prop="term_days" label="账期(天)" width="90" />
                </el-table>
              </div>
              <div style="margin-top: 6px">
                <span class="muted">允许下载的签署件（signature/attachments 范围）：</span>
                <span v-if="!previewFiles.length" data-test="disc-preview-no-files">—（未包含附件范围或无已签文件）</span>
                <ul v-else class="b3-file-list" data-test="disc-preview-files">
                  <li v-for="f in previewFiles" :key="f" class="mono">{{ f }}</li>
                </ul>
              </div>
              <p class="muted" style="font-size: 12px; margin-top: 6px">
                无独立对客预览接口（TBD-49）：本预览仅在浏览器本地对已有只读字段做白名单过滤，不把内部字段带入预览 DOM；客户实际查阅走 UI-03-07（API-03-008/009/010）。
              </p>
            </div>
          </template>
        </el-card>
      </el-col>
    </el-row>

    <el-card shadow="never" style="margin-top: 12px">
      <template #header><strong>顺延与禁用能力说明（不冒充已实现）</strong></template>
      <div class="b3-deferred-list">
        <div v-for="f in DEFERRED_FEATURES" :key="f.key" class="b3-deferred-item">
          <el-button size="small" disabled :data-test="`disc-deferred-${f.key}`">{{ f.label }}（未开放）</el-button>
          <span class="muted">{{ f.reason }}</span>
        </div>
      </div>
    </el-card>
  </div>
</template>
