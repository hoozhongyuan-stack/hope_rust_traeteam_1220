<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import { listRecords, getRecordOrList, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { paginate } from '@/lib/collection'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { isValidDomainHost, normalizeHost } from '@/lib/b2Permissions'
import { domainTransitionActions } from '@/lib/b2Logic'
import type { TransitionOption } from '@/lib/b2Logic'
import { formatDateTime } from '@/lib/time'

const session = useSessionStore()
const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const sites = ref<Row[]>([])
const domains = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)
const siteId = ref(typeof route.query.site === 'string' ? route.query.site : '')
const stateFilter = ref('')
const keyword = ref('')
const page = ref(1)
const pageSize = ref(20)

const createOpen = ref(false)
const createSaving = ref(false)
const createForm = reactive({ site_id: '', host: '', primary_flag: false })
const createError = ref('')

const previewOpen = ref(false)
const previewHost = ref('')
const previewPath = ref('/')
const previewLoading = ref(false)
const previewResult = ref<Row | null>(null)
const previewError = ref<unknown>(null)

// PATCH 修改域名策略（跳主域/证书/主域）
const patchOpen = ref(false)
const patchTarget = ref<Row | null>(null)
const patchSaving = ref(false)
const patchError = ref('')
const patchForm = reactive({ primary_flag: false, redirect_main: true, certificate_ref: '' })

// 状态流转（复验 a04 / 解绑 a05~a07 / 设主域 a08）
const actOpen = ref(false)
const actTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const actReason = ref('')
const actSaving = ref(false)

watch(siteId, (v) => {
  page.value = 1
  router.replace({ query: { ...route.query, site: v || undefined } })
})

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return domains.value.filter((d) => {
    if (siteId.value && str(d, 'site_id') !== siteId.value) return false
    if (stateFilter.value && str(d, 'verify_state') !== stateFilter.value) return false
    if (kw && !str(d, 'host').toLowerCase().includes(kw)) return false
    return true
  })
})

const pageData = computed(() => paginate(filtered.value, page.value, pageSize.value))

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    const jobs: Promise<void>[] = []
    if (session.can('API-01-083')) {
      jobs.push(ctx.guardedLoad('cms-site', () => listRecords('cms-site'), (r) => (sites.value = r)).then(() => undefined))
    }
    jobs.push(
      ctx.guardedLoad('cms-domain', () => listRecords('cms-domain'), (r) => (domains.value = r), (e) => (error.value = e)).then(() => undefined),
    )
    await Promise.all(jobs)
    if (!siteId.value && sites.value.length) siteId.value = str(sites.value[0], 'id')
  } finally {
    loading.value = false
  }
}

onMounted(loadAll)

function openCreate() {
  createForm.site_id = siteId.value || (sites.value[0] ? str(sites.value[0], 'id') : '')
  createForm.host = ''
  createForm.primary_flag = false
  createError.value = ''
  createOpen.value = true
}

async function submitCreate() {
  createError.value = ''
  const host = normalizeHost(createForm.host)
  if (!createForm.site_id) {
    createError.value = '请选择目标站点'
    return
  }
  if (!isValidDomainHost(host)) {
    createError.value = '域名格式非法：请输入合法主机名（小写字母/数字/点/连字符，≤253 字符，不含协议与路径）'
    return
  }
  createSaving.value = true
  try {
    await ctx.runAction('domain.create', () => cmsB2Api.createDomain(createForm.site_id, host, createForm.primary_flag), {
      successText: '域名绑定申请已提交（初始 pending 且 primary_flag=false；核验通过 verified 后需手动设主域或 PATCH 切主域）',
      onSuccess: async () => {
        createOpen.value = false
        await loadAll()
      },
    })
  } finally {
    createSaving.value = false
  }
}

function openPatch(row: Row) {
  patchTarget.value = row
  patchForm.primary_flag = Boolean(row.primary_flag)
  patchForm.redirect_main = Boolean(row.redirect_main)
  patchForm.certificate_ref = str(row, 'certificate_ref')
  patchError.value = ''
  patchOpen.value = true
}

async function submitPatch() {
  const row = patchTarget.value
  if (!row) return
  patchError.value = ''
  // certificate_ref 允许显式清空（传 '' 服务端归一为 NULL）；空字符串在未变更时不发
  const body: { primary_flag?: boolean; redirect_main?: boolean; certificate_ref?: string } = {}
  if (patchForm.primary_flag !== Boolean(row.primary_flag)) body.primary_flag = patchForm.primary_flag
  if (patchForm.redirect_main !== Boolean(row.redirect_main)) body.redirect_main = patchForm.redirect_main
  if (patchForm.certificate_ref.trim() !== str(row, 'certificate_ref').trim()) body.certificate_ref = patchForm.certificate_ref.trim()
  if (Object.keys(body).length === 0) {
    patchError.value = '无变更字段（01_012_EMPTY）：请修改主域、跳转主域或证书引用后再提交'
    return
  }
  patchSaving.value = true
  try {
    await ctx.runAction('domain.update', () => cmsB2Api.patchDomain(str(row, 'id'), body, Number(row.row_version || 1)), {
      throwOnError: true,
      localBody: body,
      latestLoader: () => getRecordOrList('cms-domain', str(row, 'id')),
      retryTask: (nv) => cmsB2Api.patchDomain(str(row, 'id'), body, nv),
      fieldLabels: { primary_flag: '是否主域', redirect_main: '跳转主域', certificate_ref: '证书引用' },
      onSuccess: async () => {
        patchOpen.value = false
        ElMessage.success('域名策略已保存（If-Match 版本校验通过）')
        await loadAll()
      },
    })
  } catch (err) {
    patchError.value = err instanceof Error ? err.message : String(err)
  } finally {
    patchSaving.value = false
  }
}

function startAction(row: Row, opt: TransitionOption) {
  if (opt.disabledReason) return
  actTarget.value = { row, opt }
  actReason.value = opt.reasonDefault
  actOpen.value = true
}

async function submitAction() {
  if (!actTarget.value) return
  const { row, opt } = actTarget.value
  if (!actReason.value.trim()) {
    ElMessage.warning('请填写操作原因（1~500 字）')
    return
  }
  actSaving.value = true
  try {
    await ctx.runTransition(opt.ruleId, {
  resource: 'cms-domain',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => cmsB2Api.domainAction(str(row, 'id'), opt.act, actReason.value.trim(), v),
  onSuccess: async () => {
        actOpen.value = false
        await loadAll()
      },
})
  } finally {
    actSaving.value = false
  }
}

function openSnapshot(host: string) {
  previewHost.value = host
  previewPath.value = '/'
  previewResult.value = null
  previewError.value = null
  previewOpen.value = true
}

async function runPreview() {
  previewLoading.value = true
  previewError.value = null
  previewResult.value = null
  try {
    previewResult.value = await cmsB2Api.renderPublic(normalizeHost(previewHost.value), previewPath.value || '/', 'pc')
  } catch (err) {
    previewError.value = err
  } finally {
    previewLoading.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="域名与访问策略"
      ui-code="UI-01-15"
      description="域名绑定、策略修改、复验、设/切主域与解绑已接真实接口；主域仅 verified 可切，解绑原主域后服务端在同站其余 verified 域名中顺位递补"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 域名与访问策略</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button @click="router.push('/cms/sites')">站点管理</el-button>
        <ActionButton rule-id="domain.create" label="申请域名绑定" test-id="create-domain-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09']" />

    <div class="panel">
      <div class="query-bar">
        <SiteSelect v-model="siteId" :sites="sites" placeholder="按站点筛选域名" />
        <el-select v-model="stateFilter" clearable placeholder="全部验证状态" class="small" style="width: 160px" @change="page = 1">
          <el-option v-for="s in ['pending', 'verified', 'failed', 'released']" :key="s" :label="enumLabel(s)" :value="s" />
        </el-select>
        <el-input v-model="keyword" clearable placeholder="搜索 host" style="width: 240px" @input="page = 1" />
        <span class="muted" style="font-size: 12px">提示：行内「策略修改」可改跳主域/证书引用与主域；主域核验由系统任务完成，前端不提供伪造 verified 按钮。</span>
      </div>

      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table v-if="pageData.items.length || loading" :data="pageData.items" v-loading="loading" row-key="id" data-test="domains-table">
        <el-table-column label="主机名 host" min-width="190" fixed="left">
          <template #default="{ row }">
            <span class="mono" style="font-weight: 600">{{ row.host }}</span>
          </template>
        </el-table-column>
        <el-table-column label="主域" width="90">
          <template #default="{ row }">
            <StatusPill :value="row.primary_flag ? 'active' : 'draft'" :label="row.primary_flag ? '主域名' : '普通域'" />
          </template>
        </el-table-column>
        <el-table-column label="验证状态" width="110">
          <template #default="{ row }"><StatusPill :value="row.verify_state" :label="enumLabel(row.verify_state)" /></template>
        </el-table-column>
        <el-table-column label="跳主域" width="80">
          <template #default="{ row }">{{ row.redirect_main ? '是' : '否' }}</template>
        </el-table-column>
        <el-table-column label="证书引用" min-width="120">
          <template #default="{ row }">{{ row.certificate_ref || '未配置' }}</template>
        </el-table-column>
        <el-table-column label="绑定时间" width="165">
          <template #default="{ row }">{{ formatDateTime(str(row, 'bound_at') || str(row, 'created_at')) }}</template>
        </el-table-column>
        <el-table-column label="操作" min-width="420" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px" :data-test="`domain-row-ops-${row.id}`">
              <el-button size="small" link type="primary" @click="openSnapshot(str(row, 'host'))">访问解析</el-button>
              <ActionButton rule-id="domain.update" label="策略修改" size="small" link :test-id="`domain-patch-${row.id}`" :disabled-reason="row.released_at || row.verify_state === 'released' ? '已解绑域名不可修改' : ''" @click="openPatch(row)" />
              <template v-for="opt in domainTransitionActions(row)" :key="opt.act">
                <el-tooltip v-if="opt.disabledReason" :content="opt.disabledReason" placement="top">
                  <span><el-button size="small" disabled>{{ opt.label }}</el-button></span>
                </el-tooltip>
                <ActionButton
                  v-else
                  :rule-id="opt.ruleId"
                  :label="opt.label"
                  size="small"
                  :danger="opt.danger"
                  :type="opt.danger ? 'danger' : 'primary'"
                  plain
                  :test-id="`domain-act-${opt.act}-${row.id}`"
                  @click="startAction(row, opt)"
                />
              </template>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-else
        :filter-empty="Boolean(siteId || stateFilter || keyword) && domains.length > 0"
        description="当前范围内暂无域名绑定记录。域名完成验证且站点发布启用后方可公开访问。"
        :can-create="ctx.canDo('domain.create')"
        create-label="申请域名绑定"
        @clear="siteId = ''; stateFilter = ''; keyword = ''"
        @create="openCreate"
      />

      <div v-if="filtered.length" class="pager-bar">
        <el-pagination
          v-model:current-page="page"
          v-model:page-size="pageSize"
          :total="filtered.length"
          :page-sizes="[20, 40, 50]"
          layout="total, sizes, prev, pager, next"
          @size-change="page = 1"
        />
      </div>
    </div>

    <el-dialog v-model="createOpen" title="申请域名绑定（API-01-012）" width="520px" style="max-width: calc(100vw - 32px)">
      <el-alert
        type="info"
        :closable="false"
        show-icon
        title="新建恒为 pending 且 primary_flag=false（不抢占既有主域）"
        description="后端已修正：新建时即便勾选 primary_flag 也只记录申请意向（primary_requested），须待核验 verified 后通过行内「设为主域」(a08) 或「策略修改」切换主域。同一未解绑 host 全局唯一。"
        style="margin-bottom: 14px"
      />
      <div v-if="createError" class="field-error-msg" role="alert">{{ createError }}</div>
      <el-form label-position="top" style="margin-top: 12px" @submit.prevent="submitCreate">
        <el-form-item label="绑定站点" required>
          <el-select v-model="createForm.site_id" placeholder="选择目标站点" style="width: 100%">
            <el-option v-for="s in sites" :key="str(s, 'id')" :value="str(s, 'id')" :label="`${str(s, 'name')}（${str(s, 'code')}）`" />
          </el-select>
        </el-form-item>
        <el-form-item label="主机名 host" required>
          <el-input v-model="createForm.host" placeholder="如 www.example.com" maxlength="253" data-test="domain-host-input" @blur="createForm.host = normalizeHost(createForm.host)" />
        </el-form-item>
        <el-form-item label="设为主域名意向 primary_flag">
          <el-checkbox v-model="createForm.primary_flag">提交设主域意向（需 verified 后再执行设主域生效）</el-checkbox>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="domain.create" label="提交域名绑定申请" :loading="createSaving" test-id="submit-domain-btn" @click="submitCreate" />
      </template>
    </el-dialog>

    <el-dialog v-model="patchOpen" :title="`修改域名策略 · ${str(patchTarget, 'host')}`" width="540px" data-test="domain-patch-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />
      <div v-if="patchError" class="field-error-msg" role="alert" data-test="domain-patch-error">{{ patchError }}</div>
      <el-form label-position="top" @submit.prevent="submitPatch">
        <el-form-item label="是否主域名 primary_flag（仅 verified 可开启）">
          <el-switch v-model="patchForm.primary_flag" data-test="domain-patch-primary" />
          <span v-if="patchForm.primary_flag && str(patchTarget, 'verify_state') !== 'verified'" class="field-error-msg" style="margin-left: 8px">当前非 verified，服务端将返回 409 01_012_PRIMARY</span>
        </el-form-item>
        <el-form-item label="自动跳转主域 redirect_main">
          <el-switch v-model="patchForm.redirect_main" data-test="domain-patch-redirect" />
        </el-form-item>
        <el-form-item label="证书引用 certificate_ref（≤160 字，清空表示移除引用）">
          <el-input v-model="patchForm.certificate_ref" maxlength="160" data-test="domain-patch-cert" />
        </el-form-item>
        <div class="muted" style="font-size: 12px">当前 row_version = v{{ patchTarget?.row_version }}（PATCH If-Match 基准为该域名自身版本）</div>
      </el-form>
      <template #footer>
        <el-button @click="patchOpen = false">取消</el-button>
        <ActionButton rule-id="domain.update" label="保存域名策略" :loading="patchSaving" test-id="submit-domain-patch" @click="submitPatch" />
      </template>
    </el-dialog>

    <el-dialog v-model="actOpen" :title="`域名操作 · ${actTarget?.opt.label || ''}`" width="500px" data-test="domain-action-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-alert
        v-if="actTarget?.opt.ruleId === 'domain.unbind'"
        type="warning"
        :closable="false"
        show-icon
        title="解绑后不可复验，公开解析立即失效"
        :description="actTarget.row.primary_flag ? '当前为原主域名：解绑后服务端自动在同站其余 verified 未解绑域名中按绑定时间顺位提升主域（若无其他 verified 域名则站点暂无主域）。' : '解绑后 verify_state 变为 released 终态并写入 released_at。'"
        style="margin-bottom: 12px"
      />
      <el-form label-position="top" @submit.prevent="submitAction">
        <el-form-item :label="`操作原因（动作码 ${actTarget?.opt.act}，1~500 字）`" required>
          <el-input v-model="actReason" type="textarea" :rows="3" maxlength="500" data-test="domain-act-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="actOpen = false">取消</el-button>
        <el-button type="primary" :loading="actSaving" :disabled="!actReason.trim()" data-test="submit-domain-act" @click="submitAction">确认提交</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="previewOpen" :title="`公开访问解析核对 · ${previewHost}`" width="720px">
      <div class="query-bar">
        <el-input v-model="previewPath" placeholder="访问路径，如 /" style="width: 220px" />
        <el-button type="primary" :loading="previewLoading" @click="runPreview">调用公开渲染接口</el-button>
      </div>
      <ErrorBanner :error="previewError" title="该域名当前不可公开解析（未核验/站点非运行态/未发布或路径不存在）" @close="previewError = null" />
      <pre v-if="previewResult" class="diff-box mono" style="max-height: 360px; white-space: pre-wrap">{{ JSON.stringify(previewResult, null, 2) }}</pre>
    </el-dialog>
  </div>
</template>
