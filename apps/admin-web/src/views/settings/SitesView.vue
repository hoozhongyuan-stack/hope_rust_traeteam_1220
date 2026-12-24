<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { settingsApi } from '@/lib/api'
import type { CmsSite } from '@/types/api'
import { formatDateTime } from '@/lib/time'
import { isUuid } from '@/lib/ids'
import { isMaskedValue } from '@/lib/mask'
import { transitionsFor, type TransitionSpec } from '@/lib/stateMachine'
import { validatePortalPolicy } from '@/lib/validators'
import { confirmDiscardIfDirty } from '@/lib/dialogs'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import MaskedText from '@/components/MaskedText.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const session = useSessionStore()

interface ThemeTemplate {
  name: string
  bg: string
  title: string
  accent: string
  darkText?: boolean
}

/** 6 套内置模板色值（UI 视觉规范 §02） */
const SITE_TEMPLATES: ThemeTemplate[] = [
  { name: '深蓝科技', bg: '#08162F', title: '#F5FAFF', accent: '#54E3ED' },
  { name: '极简白色', bg: '#FFFFFF', title: '#17253D', accent: '#1553C7' },
  { name: '黑色未来', bg: '#0B0D10', title: '#FFFFFF', accent: '#ACF887' },
  { name: '蓝紫渐变', bg: '#18163B', title: '#FFFFFF', accent: '#D9CCFF' },
  { name: '商务稳重', bg: '#F4F7FA', title: '#1B304B', accent: '#174A80', darkText: true },
  { name: '创意动态', bg: '#171326', title: '#FFFFFF', accent: '#FFB68D' },
]

const sites = ref<CmsSite[]>([])
const loading = ref(false)
const error = ref<unknown>(null)
const keyword = ref('')
const statusFilter = ref('')

const drawerVisible = ref(false)
const selectedId = ref('')
const activeTab = ref('basic')

// 新建站点
const createVisible = ref(false)
const createForm = reactive({
  code: '',
  name: '',
  company: '',
  phone: '',
  address: '',
  theme: '深蓝科技',
  logo_id: '',
  seoTitle: '',
  seoDescription: '',
  indexable: true,
  portalEnabled: false,
  portalRegistration: false,
  portalReview: true,
})
const createInitial = ref('')
const createError = ref<unknown>(null)
const createSaving = ref(false)

// 基础资料
const basicForm = reactive({
  name: '',
  company: '',
  address: '',
  phoneNew: '',
  clearPhone: false,
  seoTitle: '',
  seoDescription: '',
  indexable: true,
})
const basicError = ref<unknown>(null)
const basicSaving = ref(false)

// 品牌与入口
const brandForm = reactive({
  theme: '深蓝科技',
  logo_id: '',
  enabled: false,
  registration: false,
  review: true,
})
const brandError = ref<unknown>(null)
const brandSaving = ref(false)

// 状态流转
const transRow = ref<CmsSite | null>(null)
const transSpec = ref<TransitionSpec | null>(null)
const transVisible = ref(false)

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return sites.value.filter((s) => {
    if (statusFilter.value && s.status !== statusFilter.value) return false
    if (kw && !`${s.code} ${s.name} ${s.company}`.toLowerCase().includes(kw)) return false
    return true
  })
})

const selectedSite = computed(() => sites.value.find((s) => s.id === selectedId.value) || null)
const selectedIsRecycled = computed(() => selectedSite.value?.status === 'recycled')

const brandPolicyError = computed(() =>
  validatePortalPolicy({ enabled: brandForm.enabled, registration: brandForm.registration, review: brandForm.review }).message || '',
)

const activeThemeTemplate = computed(
  () => SITE_TEMPLATES.find((t) => t.name === brandForm.theme) || SITE_TEMPLATES[0]!,
)

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    sites.value = await settingsApi.sites()
  } catch (err) {
    error.value = err
    sites.value = []
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  void loadAll()
})

function siteTransitionApiId(t: TransitionSpec): string {
  return t.apiId
}

function openCreate() {
  Object.assign(createForm, {
    code: '',
    name: '',
    company: '',
    phone: '',
    address: '',
    theme: '深蓝科技',
    logo_id: '',
    seoTitle: '',
    seoDescription: '',
    indexable: true,
    portalEnabled: false,
    portalRegistration: false,
    portalReview: true,
  })
  createInitial.value = JSON.stringify(createForm)
  createError.value = null
  createVisible.value = true
}

async function beforeCreateClose(done: () => void) {
  if (await confirmDiscardIfDirty(JSON.stringify(createForm) !== createInitial.value)) done()
}

async function submitCreate() {
  createError.value = null
  if (!createForm.code.trim() || !createForm.name.trim() || !createForm.company.trim()) {
    createError.value = new Error('站点编码、名称与对外公司名称均为必填项')
    return
  }
  if (createForm.logo_id.trim() && !isUuid(createForm.logo_id.trim())) {
    createError.value = new Error('logo_id 须为合法 UUID 或留空')
    return
  }
  const policyCheck = validatePortalPolicy({
    enabled: createForm.portalEnabled,
    registration: createForm.portalRegistration,
    review: createForm.portalReview,
  })
  if (!policyCheck.ok) {
    createError.value = new Error(policyCheck.message || '入口策略冲突')
    return
  }
  createSaving.value = true
  try {
    const branding: Record<string, unknown> = { theme: createForm.theme }
    if (createForm.logo_id.trim()) branding.logo_id = createForm.logo_id.trim()
    const res = await settingsApi.createSite({
      code: createForm.code.trim(),
      name: createForm.name.trim(),
      company: createForm.company.trim(),
      contacts: { phone: createForm.phone.trim(), address: createForm.address.trim() },
      branding,
      seo: {
        title: createForm.seoTitle.trim() || createForm.name.trim(),
        description: createForm.seoDescription.trim(),
        indexable: createForm.indexable,
      },
      portal_policy: {
        enabled: createForm.portalEnabled,
        registration: createForm.portalRegistration,
        review: createForm.portalReview,
      },
    })
    createVisible.value = false
    ElMessage.success('站点草稿已创建（不占运行配额）；请在详情中配置品牌与入口，或执行启用流转')
    await loadAll()
    const found = sites.value.find((s) => s.id === res.site_id)
    if (found) openSite(found)
  } catch (err) {
    createError.value = err
  } finally {
    createSaving.value = false
  }
}

function openSite(row: CmsSite) {
  selectedId.value = row.id
  activeTab.value = 'basic'
  fillSiteForms(row)
  drawerVisible.value = true
}

function fillSiteForms(row: CmsSite) {
  basicForm.name = row.name
  basicForm.company = row.company
  basicForm.address = String(row.contacts?.address || '')
  basicForm.phoneNew = ''
  basicForm.clearPhone = false
  basicForm.seoTitle = String(row.seo?.title || '')
  basicForm.seoDescription = String(row.seo?.description || '')
  basicForm.indexable = row.seo?.indexable !== false

  brandForm.theme = String(row.branding?.theme || '深蓝科技')
  brandForm.logo_id = row.branding?.logo_id ? String(row.branding.logo_id) : ''
  brandForm.enabled = Boolean(row.portal_policy?.enabled)
  brandForm.registration = Boolean(row.portal_policy?.registration)
  brandForm.review = row.portal_policy?.review !== false
  basicError.value = null
  brandError.value = null
}

async function submitBasic() {
  const row = selectedSite.value
  if (!row || selectedIsRecycled.value) return
  basicError.value = null
  if (!basicForm.name.trim() || !basicForm.company.trim()) {
    basicError.value = new Error('站点名称与公司名称不能为空')
    return
  }

  const patch: Record<string, unknown> = {}
  if (basicForm.name.trim() !== row.name) patch.name = basicForm.name.trim()
  if (basicForm.company.trim() !== row.company) patch.company = basicForm.company.trim()

  // contacts 在后端为整组覆盖：若原手机号被掩码且用户未输入新号码/未勾选清空，禁止静默丢号
  const originalPhone = row.contacts?.phone
  const phoneMasked = isMaskedValue(originalPhone)
  const wantsContactChange =
    basicForm.address !== String(row.contacts?.address || '') ||
    Boolean(basicForm.phoneNew.trim()) ||
    basicForm.clearPhone
  if (wantsContactChange) {
    if (phoneMasked && originalPhone && !basicForm.phoneNew.trim() && !basicForm.clearPhone) {
      basicError.value = new Error('当前联系电话为权限掩码，修改联系方式组前请输入完整新手机号（或勾选清空联系电话），避免掩码覆盖原号码。')
      return
    }
    patch.contacts = {
      phone: basicForm.clearPhone ? '' : basicForm.phoneNew.trim() || String(originalPhone || ''),
      address: basicForm.address.trim(),
    }
  }

  const newSeo = {
    title: basicForm.seoTitle.trim(),
    description: basicForm.seoDescription.trim(),
    indexable: basicForm.indexable,
  }
  if (JSON.stringify(newSeo) !== JSON.stringify({ title: String(row.seo?.title || ''), description: String(row.seo?.description || ''), indexable: row.seo?.indexable !== false })) {
    patch.seo = newSeo
  }

  if (Object.keys(patch).length === 0) {
    ElMessage.warning('没有变更字段，未发起写入')
    return
  }

  basicSaving.value = true
  try {
    const res = await settingsApi.updateSite(row.id, row.row_version, patch)
    row.row_version = res.row_version
    await loadAll()
    fillSiteForms(selectedSite.value || row)
    ElMessage.success('站点基础资料已保存')
  } catch (err) {
    basicError.value = err
  } finally {
    basicSaving.value = false
  }
}

async function submitBrand() {
  const row = selectedSite.value
  if (!row || brandPolicyError.value) return
  brandError.value = null
  if (brandForm.logo_id.trim() && !isUuid(brandForm.logo_id.trim())) {
    brandError.value = new Error('logo_id 须为合法 UUID 或留空')
    return
  }
  brandSaving.value = true
  try {
    const branding: Record<string, unknown> = { theme: brandForm.theme }
    if (brandForm.logo_id.trim()) branding.logo_id = brandForm.logo_id.trim()
    const res = await settingsApi.saveBranding(row.id, row.row_version, {
      branding,
      portal_policy: {
        enabled: brandForm.enabled,
        registration: brandForm.registration,
        review: brandForm.review,
      },
    })
    row.row_version = res.row_version
    ElMessage.success('站点品牌与客户入口已保存（按组完整替换）')
    await loadAll()
    if (selectedSite.value) {
      selectedSite.value.row_version = res.row_version
    }
  } catch (err) {
    brandError.value = err
  } finally {
    brandSaving.value = false
  }
}

function openTransition(row: CmsSite, t: TransitionSpec) {
  transRow.value = row
  transSpec.value = t
  transVisible.value = true
}

async function doTransition(payload: { reason: string }) {
  if (!transRow.value || !transSpec.value) return
  await settingsApi.transitionSite(transRow.value.id, transRow.value.row_version, transSpec.value.code, payload.reason)
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="站点管理与品牌资料"
      ui-code="UI-01-14"
      description="B1 站点配置子集：站点登记、基础资料、品牌与客户入口（G29）、站点启停；装修与发布属 B2"
    >
      <template #breadcrumb>系统设置 / 站点配置（官网管理 UI-01-14）</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新站点</el-button>
        <el-button v-if="session.can('API-01-010')" type="primary" data-test="create-site-btn" @click="openCreate">新增品牌站点</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="panel">
      <div class="query-bar">
        <el-input v-model="keyword" clearable placeholder="搜索站点编码、名称或公司" />
        <el-select v-model="statusFilter" clearable placeholder="全部站点状态" style="width: 160px">
          <el-option label="草稿" value="draft" />
          <el-option label="运行中" value="active" />
          <el-option label="维护中" value="maintenance" />
          <el-option label="停用" value="disabled" />
          <el-option label="已回收" value="recycled" />
        </el-select>
      </div>

      <el-table v-if="filtered.length || loading" :data="filtered" v-loading="loading" row-key="id">
        <el-table-column prop="code" label="编码" width="100" fixed="left" />
        <el-table-column prop="name" label="站点名称" min-width="140" show-overflow-tooltip />
        <el-table-column prop="company" label="对外企业名称" min-width="180" show-overflow-tooltip />
        <el-table-column label="状态" width="105">
          <template #default="{ row }"><StatusPill :value="row.status" /></template>
        </el-table-column>
        <el-table-column label="主题" width="110">
          <template #default="{ row }">{{ row.branding?.theme || '未设置' }}</template>
        </el-table-column>
        <el-table-column label="客户入口" width="110">
          <template #default="{ row }">
            <StatusPill :value="row.portal_policy?.enabled ? 'active' : 'draft'" :label="row.portal_policy?.enabled ? '已开启' : '已关闭'" />
          </template>
        </el-table-column>
        <el-table-column label="联系电话（按权限）" width="160">
          <template #default="{ row }"><MaskedText :value="row.contacts?.phone" label="联系电话" /></template>
        </el-table-column>
        <el-table-column label="操作" width="210" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button size="small" type="primary" link data-test="open-site-detail" @click="openSite(row)">资料/品牌</el-button>
              <el-button
                v-for="t in transitionsFor('cms_site', row).filter((x) => session.can(siteTransitionApiId(x)))"
                :key="t.code"
                size="small"
                :type="t.danger ? 'danger' : 'success'"
                link
                @click="openTransition(row, t)"
              >
                {{ t.label }}
              </el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock v-else :filter-empty="Boolean(keyword || statusFilter)" description="暂无品牌站点" :can-create="session.can('API-01-010')" create-label="新增品牌站点" @clear="keyword = ''; statusFilter = ''" @create="openCreate" />
    </div>

    <!-- 新增站点抽屉 -->
    <el-drawer v-model="createVisible" title="新增品牌站点（API-01-010）" size="640px" :before-close="beforeCreateClose" destroy-on-close>
      <ErrorBanner :error="createError" @close="createError = null" />
      <el-form label-position="top">
        <div style="display: grid; grid-template-columns: 1fr 2fr; gap: 12px">
          <el-form-item label="站点编码 code" required>
            <el-input v-model="createForm.code" maxlength="40" placeholder="如 brand-b" />
          </el-form-item>
          <el-form-item label="站点名称 name" required>
            <el-input v-model="createForm.name" maxlength="120" />
          </el-form-item>
        </div>
        <el-form-item label="对外公司名称 company" required>
          <el-input v-model="createForm.company" maxlength="200" />
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="联系电话 phone（可选）">
            <el-input v-model="createForm.phone" maxlength="40" />
          </el-form-item>
          <el-form-item label="地址 address（可选）">
            <el-input v-model="createForm.address" maxlength="300" />
          </el-form-item>
        </div>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="默认主题模板 theme">
            <el-select v-model="createForm.theme">
              <el-option v-for="t in SITE_TEMPLATES" :key="t.name" :label="t.name" :value="t.name" />
            </el-select>
          </el-form-item>
          <el-form-item label="Logo 文件 ID logo_id（可选 UUID）">
            <el-input v-model="createForm.logo_id" class="mono" placeholder="留空表示暂未绑定" />
          </el-form-item>
        </div>
        <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
          <el-form-item label="SEO 标题 title（可选，默认同站点名）">
            <el-input v-model="createForm.seoTitle" maxlength="200" />
          </el-form-item>
          <el-form-item label="SEO 描述 description（可选）">
            <el-input v-model="createForm.seoDescription" maxlength="500" />
          </el-form-item>
        </div>
        <el-checkbox v-model="createForm.indexable">允许搜索引擎收录（indexable）</el-checkbox>

        <el-divider content-position="left">客户入口规则 portal_policy</el-divider>
        <div class="actions-row">
          <el-checkbox v-model="createForm.portalEnabled">开启客户入口（enabled）</el-checkbox>
          <el-checkbox v-model="createForm.portalRegistration">开放客户注册（registration）</el-checkbox>
          <el-checkbox v-model="createForm.portalReview" :disabled="!createForm.portalRegistration">注册需审核（review）</el-checkbox>
        </div>
      </el-form>
      <template #footer>
        <el-button :disabled="createSaving" @click="beforeCreateClose(() => (createVisible = false))">取消</el-button>
        <el-button type="primary" :loading="createSaving" @click="submitCreate">创建站点草稿</el-button>
      </template>
    </el-drawer>

    <!-- 站点配置抽屉 -->
    <el-drawer v-model="drawerVisible" :title="selectedSite ? `站点配置 · ${selectedSite.name}（${selectedSite.code}）` : '站点配置'" size="680px">
      <template v-if="selectedSite">
        <div class="actions-row" style="margin-bottom: 12px">
          <StatusPill :value="selectedSite.status" />
          <span class="mono muted">row_version=v{{ selectedSite.row_version }}</span>
          <span class="muted" style="font-size: 12px">更新于 {{ formatDateTime(selectedSite.updated_at) }}</span>
        </div>
        <el-alert v-if="selectedIsRecycled" type="warning" :closable="false" title="该站点已移入回收站，基础资料不可编辑（01_034_STATE）。可通过「从回收恢复」恢复为停用状态。" style="margin-bottom: 12px" />

        <el-tabs v-model="activeTab">
          <el-tab-pane label="基础资料（API-01-034）" name="basic">
            <ErrorBanner :error="basicError" @close="basicError = null" />
            <el-form label-position="top">
              <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
                <el-form-item label="站点名称">
                  <el-input v-model="basicForm.name" maxlength="120" :disabled="selectedIsRecycled || !session.can('API-01-034')" />
                </el-form-item>
                <el-form-item label="对外公司名称">
                  <el-input v-model="basicForm.company" maxlength="200" :disabled="selectedIsRecycled || !session.can('API-01-034')" />
                </el-form-item>
              </div>
              <el-form-item label="联系电话（当前值按权限展示）">
                <div style="margin-bottom: 6px"><MaskedText :value="selectedSite.contacts?.phone" label="联系电话" /></div>
                <el-input v-model="basicForm.phoneNew" maxlength="40" placeholder="输入完整新手机号以更换（不回填掩码值）" :disabled="selectedIsRecycled || !session.can('API-01-034')" />
                <el-checkbox v-model="basicForm.clearPhone" style="margin-top: 6px">明确清空联系电话</el-checkbox>
              </el-form-item>
              <el-form-item label="地址 address">
                <el-input v-model="basicForm.address" maxlength="300" :disabled="selectedIsRecycled || !session.can('API-01-034')" />
              </el-form-item>
              <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
                <el-form-item label="SEO 标题">
                  <el-input v-model="basicForm.seoTitle" maxlength="200" :disabled="selectedIsRecycled || !session.can('API-01-034')" />
                </el-form-item>
                <el-form-item label="SEO 描述">
                  <el-input v-model="basicForm.seoDescription" maxlength="500" :disabled="selectedIsRecycled || !session.can('API-01-034')" />
                </el-form-item>
              </div>
              <el-checkbox v-model="basicForm.indexable" :disabled="selectedIsRecycled || !session.can('API-01-034')">允许搜索引擎收录</el-checkbox>
              <div style="margin-top: 16px">
                <el-button v-if="session.can('API-01-034')" type="primary" :loading="basicSaving" :disabled="selectedIsRecycled" @click="submitBasic">保存基础资料</el-button>
              </div>
            </el-form>
          </el-tab-pane>

          <el-tab-pane label="品牌与客户入口（G29）" name="brand">
            <ErrorBanner :error="brandError" @close="brandError = null" />

            <div class="theme-preview" :style="{ background: activeThemeTemplate.bg, color: activeThemeTemplate.title }">
              <div style="font-size: 12px; opacity: 0.85">站点主题预览 · {{ brandForm.theme }}</div>
              <div style="font-size: 18px; font-weight: 600; margin: 4px 0 10px">{{ selectedSite.name }}</div>
              <span class="theme-btn" :style="{ background: activeThemeTemplate.accent, color: '#08162F' }">预约演示</span>
            </div>

            <el-form label-position="top" style="margin-top: 16px">
              <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
                <el-form-item label="品牌主题 theme">
                  <el-select v-model="brandForm.theme" :disabled="!session.can('API-01-139')">
                    <el-option v-for="t in SITE_TEMPLATES" :key="t.name" :label="t.name" :value="t.name" />
                  </el-select>
                </el-form-item>
                <el-form-item label="明色 Logo ID logo_id（可选 UUID）">
                  <el-input v-model="brandForm.logo_id" class="mono" placeholder="留空清除品牌对象内 logo_id 绑定" :disabled="!session.can('API-01-139')" />
                </el-form-item>
              </div>

              <el-divider content-position="left">客户入口策略 portal_policy</el-divider>
              <el-form-item label="开启客户登录入口 enabled">
                <el-switch v-model="brandForm.enabled" :disabled="!session.can('API-01-139')" />
              </el-form-item>
              <el-form-item label="开放客户自助注册 registration（关闭入口时禁止开放注册）">
                <el-switch v-model="brandForm.registration" :disabled="!session.can('API-01-139')" />
              </el-form-item>
              <el-form-item label="注册后需企业审核 review">
                <el-switch v-model="brandForm.review" :disabled="!session.can('API-01-139') || !brandForm.registration" />
              </el-form-item>

              <div v-if="brandPolicyError" class="text-danger" style="font-size: 12px; margin-bottom: 12px" data-test="portal-policy-error">{{ brandPolicyError }}</div>
              <div class="muted" style="font-size: 12px; margin-bottom: 12px">
                API-01-139 会按组完整替换 branding 与 portal_policy 两组对象；保存后客户中心下次进入时读取新配置（正式发布策略在 B2 收口）。
              </div>
              <el-button v-if="session.can('API-01-139')" type="primary" :loading="brandSaving" :disabled="Boolean(brandPolicyError)" data-test="save-branding-btn" @click="submitBrand">
                保存站点品牌与入口
              </el-button>
            </el-form>
          </el-tab-pane>

          <el-tab-pane label="状态流转（SM0101-1）" name="state">
            <div class="actions-row">
              <el-button
                v-for="t in transitionsFor('cms_site', selectedSite).filter((x) => session.can(siteTransitionApiId(x)))"
                :key="t.code"
                :type="t.danger ? 'danger' : 'primary'"
                plain
                @click="openTransition(selectedSite, t)"
              >
                {{ t.label }}（{{ t.code }}）
              </el-button>
            </div>
            <p class="muted" style="font-size: 12px; margin-top: 12px">
              启用条件：站点名称与公司名称非空（服务端校验 01_036_GUARD）。部分动作编码（A02/A03/A06/A08）复用页面语义按钮，服务端按具体动作编码单独鉴权（site_operator 仅授予部分动作时可能返回 403，属正常鉴权拒绝）。
            </p>
          </el-tab-pane>
        </el-tabs>
      </template>
    </el-drawer>

    <ReasonDialog
      v-model="transVisible"
      :title="transSpec?.label || '站点状态流转'"
      :action-label="transSpec?.label || '确认'"
      :target-summary="transRow ? `${transRow.name}（${transRow.code}）· 当前状态 ${transRow.status}` : ''"
      :impact-text="transSpec?.danger ? '站点停用或回收将影响客户入口访问与后续配额；历史配置保留。请确认已完成业务沟通与页面维护提示。' : '状态流转按 SM0101-1 边执行并写审计；若动作编码未被当前角色授予，服务端将返回 403。'"
      :danger="Boolean(transSpec?.danger)"
      :reason-max="500"
      :submit="doTransition"
      @success="async () => { await loadAll() }"
    />
  </div>
</template>

<style scoped>
.theme-preview {
  border-radius: 12px;
  padding: 20px;
  border: 1px solid var(--color-border);
}

.theme-btn {
  display: inline-block;
  padding: 6px 16px;
  border-radius: 6px;
  font-size: 13px;
  font-weight: 600;
}
</style>
