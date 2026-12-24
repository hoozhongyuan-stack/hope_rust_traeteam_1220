<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import SiteSelect from '@/components/b2/SiteSelect.vue'
import { listRecords, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { useSessionStore } from '@/stores/session'
import { paginate } from '@/lib/collection'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { isValidDomainHost, normalizeHost } from '@/lib/b2Permissions'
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
      successText: createForm.primary_flag
        ? '域名申请已提交并设为主域标记（初始 pending，需系统核验通过 verified 后才可作为公开入口）'
        : '域名绑定申请已提交（初始 pending，待系统核验）',
      onSuccess: async () => {
        createOpen.value = false
        await loadAll()
      },
    })
  } finally {
    createSaving.value = false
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
      description="申请域名绑定与真实验证状态核对；只有已验证（verified）且为主域的域名在站点运行时解析公开访问（未核验域名不回落其他站）"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 域名与访问策略</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button @click="router.push('/cms/sites')">站点管理</el-button>
        <ActionButton rule-id="domain.create" label="申请域名绑定" test-id="create-domain-btn" @click="openCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G02', 'B2-FE-G10']" />

    <div class="panel">
      <div class="query-bar">
        <SiteSelect v-model="siteId" :sites="sites" placeholder="按站点筛选域名" />
        <el-select v-model="stateFilter" clearable placeholder="全部验证状态" class="small" style="width: 160px" @change="page = 1">
          <el-option v-for="s in ['pending', 'verified', 'failed', 'released']" :key="s" :label="enumLabel(s)" :value="s" />
        </el-select>
        <el-input v-model="keyword" clearable placeholder="搜索 host" style="width: 240px" @input="page = 1" />
        <el-tooltip content="主域切换接口未挂载（B2-FE-G02）" placement="top">
          <span><el-button disabled>切换主域名</el-button></span>
        </el-tooltip>
        <el-tooltip content="证书绑定/更换接口未挂载（B2-FE-G02）" placement="top">
          <span><el-button disabled>证书引用设置</el-button></span>
        </el-tooltip>
      </div>

      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table v-if="pageData.items.length || loading" :data="pageData.items" v-loading="loading" row-key="id">
        <el-table-column label="主机名 host" min-width="200" fixed="left">
          <template #default="{ row }">
            <span class="mono" style="font-weight: 600">{{ row.host }}</span>
          </template>
        </el-table-column>
        <el-table-column label="主域" width="90">
          <template #default="{ row }">
            <StatusPill :value="row.primary_flag ? 'active' : 'draft'" :label="row.primary_flag ? '主域名' : '普通域'" />
          </template>
        </el-table-column>
        <el-table-column label="验证状态" width="120">
          <template #default="{ row }"><StatusPill :value="row.verify_state" :label="enumLabel(row.verify_state)" /></template>
        </el-table-column>
        <el-table-column label="跳主域" width="100">
          <template #default="{ row }">{{ row.redirect_main ? '是' : '否' }}（只读）</template>
        </el-table-column>
        <el-table-column label="证书引用" min-width="140">
          <template #default="{ row }">{{ row.certificate_ref || '未配置（修改接口未开放）' }}</template>
        </el-table-column>
        <el-table-column label="绑定/解绑时间" min-width="170">
          <template #default="{ row }">{{ formatDateTime(str(row, 'bound_at') || str(row, 'created_at')) }}</template>
        </el-table-column>
        <el-table-column label="操作" width="330" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px">
              <el-button size="small" link type="primary" @click="openSnapshot(str(row, 'host'))">访问解析核对</el-button>
              <el-tooltip :content="row.verify_state === 'released' ? '已解绑为终态，不可复验' : '复验接口 API-01-041 未在后端挂载（B2-FE-G02）'" placement="top">
                <span><el-button size="small" disabled>复验</el-button></span>
              </el-tooltip>
              <el-tooltip
                :content="row.primary_flag ? '解绑主域前置「已退出主域」，退出主域与解绑接口均未挂载（TBD-13 / B2-FE-G02）' : '解绑接口 API-01-042 未在后端挂载（B2-FE-G02）'"
                placement="top"
              >
                <span><el-button size="small" type="danger" plain disabled>解绑</el-button></span>
              </el-tooltip>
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
        title="域名核验由系统任务完成（SM0102-1）"
        description="新建记录初始 verify_state=pending。仅 pending 且后台未提供人工伪造 verified 按钮；同一未解绑 host 全局唯一（冲突 409 01_012_DOMAIN）。"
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
        <el-form-item label="设为主域名 primary_flag">
          <el-checkbox v-model="createForm.primary_flag">申请时设为主域名标记</el-checkbox>
          <div v-if="createForm.primary_flag" class="field-error-msg" style="color: #b26a00">
            注意：服务端在新建时会直接取消同站旧主域标记（未强制 verified 前置，见 B2-FE-G02 文档差异）；新域仍须核验通过 verified 后才可公开访问。
          </div>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="createOpen = false">取消</el-button>
        <ActionButton rule-id="domain.create" label="提交域名绑定申请" :loading="createSaving" test-id="submit-domain-btn" @click="submitCreate" />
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
