<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { orgApi, settingsApi } from '@/lib/api'
import type { OrgDept, SysCalendar, SysEntity, SysProfile } from '@/types/api'
import { ApiClientError } from '@/lib/http'
import { isUuid } from '@/lib/ids'
import { TIMEZONES } from '@/lib/api'
import { formatDateTime } from '@/lib/time'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import MaskedText from '@/components/MaskedText.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ReasonDialog from '@/components/ReasonDialog.vue'

const router = useRouter()
const session = useSessionStore()

const profiles = ref<SysProfile[]>([])
const entities = ref<SysEntity[]>([])
const calendars = ref<SysCalendar[]>([])
const depts = ref<OrgDept[]>([])
const rolesCount = ref(0)

const loading = ref(false)
const error = ref<unknown>(null)
const profileError = ref<unknown>(null)
const profileSaving = ref(false)
const profileConflict = ref(false)
const conflictServerView = ref<Record<string, unknown> | null>(null)

const profileForm = reactive({
  brand: '',
  default_entity_id: '',
  timezone: 'Asia/Shanghai',
  logo_id: '',
})
const logoIdTouched = ref(false)

// 新建主体
const entityDialog = ref(false)
const entityForm = reactive({ code: '', name: '', legal_no: '' })
const entitySaving = ref(false)
const entityError = ref<unknown>(null)

// 主体启停
const entityTransRow = ref<SysEntity | null>(null)
const entityTransAction = ref<'sm1501-1-a01' | 'sm1501-1-a02'>('sm1501-1-a01')
const entityTransVisible = ref(false)

const profile = computed(() => profiles.value[0] || null)
const activeEntities = computed(() => entities.value.filter((e) => e.active))
const expectedVersion = computed(() => (profile.value ? profile.value.row_version : 0))

const profileDirty = computed(() => {
  const p = profile.value
  if (!p) {
    return Boolean(profileForm.brand.trim() && profileForm.default_entity_id)
  }
  return (
    profileForm.brand.trim() !== p.brand ||
    profileForm.default_entity_id !== p.default_entity_id ||
    profileForm.timezone !== p.timezone ||
    (logoIdTouched.value && (profileForm.logo_id.trim() || null) !== (p.logo_id || null))
  )
})

const logoError = computed(() => {
  if (!logoIdTouched.value) return ''
  const v = profileForm.logo_id.trim()
  return v && !isUuid(v) ? '标识文件 ID 须为合法 UUID（仅支持绑定本人名下已就绪文件）' : ''
})

const checklist = computed(() => {
  const activeCount = activeEntities.value.length
  return [
    {
      title: '首位管理员与登录会话',
      state: session.me ? '可用' : '未配置',
      ok: Boolean(session.me),
      note: session.me ? `当前管理员会话有效（${session.me.display_name}）` : '请先登录有效管理员账号',
    },
    {
      title: '签约主体登记',
      state: activeCount > 0 ? '可用' : '未配置',
      ok: activeCount > 0,
      note: activeCount > 0 ? `当前会话可见 ${activeCount} 个启用主体（列表受会话主体隔离过滤）` : '当前会话主体下暂无可选启用主体',
    },
    {
      title: '企业初始化档案（G18）',
      state: profile.value?.ready_at ? '可用' : '未配置',
      ok: Boolean(profile.value?.ready_at),
      note: profile.value?.ready_at
        ? `首次完成时间：${formatDateTime(profile.value.ready_at)}（后续修改保留首次时间）`
        : '请填写品牌、默认主体、时区并保存档案',
    },
    {
      title: '工作日历配置',
      state: calendars.value.length > 0 ? '可用' : '未配置',
      ok: calendars.value.length > 0,
      note: calendars.value.length > 0 ? `已存在 ${calendars.value.length} 个日历版本` : '尚未建立工作日历版本',
      actionText: '前往配置',
      path: '/settings/calendars',
    },
    {
      title: '组织与角色基础',
      state: depts.value.length > 0 && rolesCount.value > 0 ? '可用' : '未配置',
      ok: depts.value.length > 0 && rolesCount.value > 0,
      note: `可见部门 ${depts.value.length} 个，角色 ${rolesCount.value} 个`,
      actionText: '前往组织树',
      path: '/org/departments',
    },
  ]
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    const [ent, prof] = await Promise.all([settingsApi.entities(), settingsApi.profiles()])
    entities.value = ent
    profiles.value = prof
  } catch (err) {
    error.value = err
  } finally {
    loading.value = false
  }
  syncProfileForm()
  const [c, d, r] = await Promise.allSettled([settingsApi.calendars(), orgApi.depts(), orgApi.roles()])
  calendars.value = c.status === 'fulfilled' ? c.value : []
  depts.value = d.status === 'fulfilled' ? d.value : []
  rolesCount.value = r.status === 'fulfilled' ? r.value.length : 0
}

function syncProfileForm() {
  const p = profile.value
  if (p) {
    profileForm.brand = p.brand
    profileForm.default_entity_id = p.default_entity_id
    profileForm.timezone = p.timezone
    profileForm.logo_id = p.logo_id || ''
  } else {
    profileForm.brand = profileForm.brand || ''
    profileForm.default_entity_id =
      profileForm.default_entity_id || activeEntities.value[0]?.id || ''
    profileForm.timezone = profileForm.timezone || 'Asia/Shanghai'
    profileForm.logo_id = ''
  }
  logoIdTouched.value = false
}

onMounted(() => {
  void loadAll()
})

async function submitProfile() {
  profileError.value = null
  profileConflict.value = false
  if (!profileForm.brand.trim() || !profileForm.default_entity_id || !profileForm.timezone) {
    profileError.value = new Error('品牌、默认主体与业务时区均为必填项')
    return
  }
  if (logoError.value) {
    profileError.value = new Error(logoError.value)
    return
  }
  profileSaving.value = true
  try {
    const body: Parameters<typeof settingsApi.saveProfile>[0] = {
      default_entity_id: profileForm.default_entity_id,
      brand: profileForm.brand.trim(),
      timezone: profileForm.timezone,
      locale: 'zh-CN',
      currency: 'CNY',
      expected_version: expectedVersion.value,
    }
    if (logoIdTouched.value) body.logo_id = profileForm.logo_id.trim() || null
    else if (profile.value?.logo_id) body.logo_id = profile.value.logo_id

    const res = await settingsApi.saveProfile(body)
    profiles.value = await settingsApi.profiles()
    syncProfileForm()
    ElMessage.success(
      res.row_version ? `企业初始化档案已保存（版本 v${res.row_version}）` : '企业初始化档案已保存',
    )
  } catch (err) {
    profileError.value = err
    if (err instanceof ApiClientError && err.code === '15_128_PROFILE_CHANGED') {
      profileConflict.value = true
      try {
        const fresh = (await settingsApi.profiles())[0] || null
        conflictServerView.value = fresh
          ? { brand: fresh.brand, default_entity_id: fresh.default_entity_id, timezone: fresh.timezone, row_version: fresh.row_version }
          : null
      } catch {
        conflictServerView.value = null
      }
    }
  } finally {
    profileSaving.value = false
  }
}

function adoptServerProfile() {
  void loadAll().then(() => {
    profileConflict.value = false
    profileError.value = null
    ElMessage.success('已载入服务端最新档案，请核对后重新修改保存')
  })
}

function openEntityCreate() {
  Object.assign(entityForm, { code: '', name: '', legal_no: '' })
  entityError.value = null
  entityDialog.value = true
}

async function submitEntityCreate() {
  entityError.value = null
  if (!entityForm.code.trim() || !entityForm.name.trim()) {
    entityError.value = new Error('主体代码与法定名称不能为空')
    return
  }
  entitySaving.value = true
  try {
    const createdRes = await settingsApi.createEntity({
      code: entityForm.code.trim(),
      name: entityForm.name.trim(),
      legal_no: entityForm.legal_no.trim() || undefined,
    })
    const createdId = createdRes.id || ''
    entityDialog.value = false
    ElMessage({
      type: 'info',
      duration: 7000,
      message: `主体登记接口已返回成功（ID: ${createdId.slice(0, 8)}…）。提示：服务端 isolation_ok 按当前会话主体隔离目标对象，非当前主体的新主体可能不在本列表显示。`,
    })
    await loadAll()
  } catch (err) {
    entityError.value = err
  } finally {
    entitySaving.value = false
  }
}

function openEntityTrans(row: SysEntity, action: 'sm1501-1-a01' | 'sm1501-1-a02') {
  entityTransRow.value = row
  entityTransAction.value = action
  entityTransVisible.value = true
}

async function doEntityTrans(payload: { reason: string }) {
  if (!entityTransRow.value) return
  await settingsApi.transitionEntity(entityTransRow.value.id, entityTransRow.value.row_version, entityTransAction.value, payload.reason)
}

</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="企业初始化与主体"
      ui-code="UI-15-01"
      description="G18 企业默认资料单例维护与多签约主体启停；主体不是独立租户"
    >
      <template #breadcrumb>系统设置 / 企业初始化与主体</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="company-layout">
      <div class="panel">
        <div class="panel-title">开通检查清单</div>
        <div class="check-list">
          <div v-for="item in checklist" :key="item.title" class="check-item">
            <div style="display: flex; justify-content: space-between; align-items: center; gap: 8px">
              <strong>{{ item.title }}</strong>
              <StatusPill :value="item.ok ? 'active' : 'scheduled'" :label="item.state" />
            </div>
            <div class="muted" style="font-size: 12px; margin-top: 6px">{{ item.note }}</div>
            <el-button v-if="item.actionText" size="small" link type="primary" style="margin-top: 4px; padding: 0" @click="router.push(item.path!)">
              {{ item.actionText }} →
            </el-button>
          </div>
        </div>
        <div class="muted" style="font-size: 12px; margin-top: 12px">
          边界：收款账户（UI-15-02）、模块开关、对象存储与备份恢复不在本轮 B1 前端获批页面范围，此处不作伪造完成标记。
        </div>
      </div>

      <div class="page-wrap">
        <div class="panel">
          <div class="panel-title">
            <span>企业初始化档案（G18 / API-15-128）</span>
            <el-tag size="small" effect="plain">expected_version={{ expectedVersion }}</el-tag>
          </div>

          <ErrorBanner :error="profileError" @close="profileError = null" @retry="loadAll" />

          <el-alert v-if="profileConflict" type="warning" :closable="false" show-icon title="档案版本冲突：服务端原单已被其他管理员更新" style="margin-bottom: 12px">
            <div class="diff-grid" style="margin-top: 8px">
              <div class="diff-box">
                <h4>服务端最新值（v{{ profile?.row_version || '—' }}）</h4>
                <pre style="margin: 0; white-space: pre-wrap; font-size: 12px">{{ JSON.stringify(conflictServerView || profile, null, 2) }}</pre>
              </div>
              <div class="diff-box">
                <h4>我的表单输入</h4>
                <pre style="margin: 0; white-space: pre-wrap; font-size: 12px">{{ JSON.stringify({ ...profileForm, expected_version: expectedVersion }, null, 2) }}</pre>
              </div>
            </div>
            <el-button size="small" type="primary" style="margin-top: 8px" @click="adoptServerProfile">载入服务端最新值到表单</el-button>
          </el-alert>

          <el-form label-position="top" :disabled="profileSaving || !session.can('API-15-128')">
            <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
              <el-form-item label="企业品牌名称 brand（必填）" required>
                <el-input v-model="profileForm.brand" maxlength="120" placeholder="品牌展示名称" data-test="profile-brand" />
              </el-form-item>
              <el-form-item label="默认签约主体 default_entity_id（必填，仅可选启用主体）" required>
                <el-select v-model="profileForm.default_entity_id" filterable placeholder="选择默认主体" style="width: 100%" data-test="profile-entity">
                  <el-option v-for="e in activeEntities" :key="e.id" :label="`${e.name}（${e.code}）`" :value="e.id" />
                </el-select>
              </el-form-item>
              <el-form-item label="业务时区 timezone（必填）" required>
                <el-select v-model="profileForm.timezone" style="width: 100%">
                  <el-option v-for="tz in TIMEZONES" :key="tz" :label="tz" :value="tz" />
                </el-select>
              </el-form-item>
              <el-form-item label="标识文件 logo_id（可选，已就绪文件 UUID）" :error="logoError">
                <el-input v-model="profileForm.logo_id" class="mono" placeholder="留空则不修改现有标识；清空请先确认" @input="logoIdTouched = true" />
                <div v-if="logoError" class="text-danger" style="font-size: 12px">{{ logoError }}</div>
              </el-form-item>
              <el-form-item label="界面语言 locale（一期固定）">
                <el-input model-value="zh-CN" disabled />
              </el-form-item>
              <el-form-item label="币种 currency（一期人民币到分）">
                <el-input model-value="CNY" disabled />
              </el-form-item>
            </div>
            <div class="actions-row">
              <el-button v-if="session.can('API-15-128')" type="primary" :loading="profileSaving" :disabled="!profileDirty || Boolean(logoError)" data-test="save-profile-btn" @click="submitProfile">
                保存企业初始化资料
              </el-button>
              <el-button v-if="profile && profileDirty" :disabled="profileSaving" @click="syncProfileForm">还原为当前档案</el-button>
              <span v-if="!profileDirty" class="muted" style="font-size: 12px">当前无未保存修改</span>
            </div>
          </el-form>
        </div>

        <div class="panel">
          <div class="panel-title">
            <span>签约主体列表（按会话主体隔离，API-15-068）</span>
            <el-button v-if="session.can('API-15-001')" type="primary" plain size="small" data-test="open-create-entity" @click="openEntityCreate">
              登记企业主体
            </el-button>
          </div>
          <el-table v-if="entities.length || loading" :data="entities" v-loading="loading" row-key="id">
            <el-table-column prop="code" label="主体代码" width="110" />
            <el-table-column prop="name" label="法定名称" min-width="190" show-overflow-tooltip />
            <el-table-column label="登记号 legal_no" width="175">
              <template #default="{ row }"><MaskedText :value="row.legal_no" label="登记号" /></template>
            </el-table-column>
            <el-table-column label="状态" width="90">
              <template #default="{ row }"><StatusPill :value="row.active" :label="row.active ? '启用' : '停用'" /></template>
            </el-table-column>
            <el-table-column label="默认主体" width="100">
              <template #default="{ row }">
                <el-tag v-if="profile?.default_entity_id === row.id" type="primary" size="small">默认</el-tag>
                <span v-else class="muted">—</span>
              </template>
            </el-table-column>
            <el-table-column label="版本" width="75">
              <template #default="{ row }"><span class="mono">v{{ row.row_version }}</span></template>
            </el-table-column>
            <el-table-column label="操作" width="130" fixed="right">
              <template #default="{ row }">
                <el-tooltip v-if="row.active && session.can('API-15-042') && profile?.default_entity_id === row.id" content="默认主体不可停用：请先在上方企业档案中切换默认主体" placement="top">
                  <span><el-button size="small" type="danger" link disabled>停用</el-button></span>
                </el-tooltip>
                <el-button v-else-if="row.active && session.can('API-15-042')" size="small" type="danger" link @click="openEntityTrans(row, 'sm1501-1-a01')">
                  停用
                </el-button>
                <el-button v-else-if="!row.active && session.can('API-15-043')" size="small" type="success" link @click="openEntityTrans(row, 'sm1501-1-a02')">
                  启用
                </el-button>
              </template>
            </el-table-column>
          </el-table>
          <el-empty v-else description="暂无签约主体" :image-size="60" />
          <div class="muted" style="font-size: 12px; margin-top: 8px">
            停用前置（服务端保护）：默认主体、含启用部门的归属主体、或唯一启用主体不可停用；停用保留既有合同与历史快照。
            主体隔离提示：服务端 isolation_ok 强制目标 entity_id 与会话 principal.entity_id（主岗部门所属主体）一致，非当前主体的主体记录与档案读取会被过滤（已登记契约缺口）。
          </div>
        </div>
      </div>
    </div>

    <el-dialog v-model="entityDialog" title="登记企业主体（API-15-001）" width="560px" :close-on-click-modal="false">
      <ErrorBanner :error="entityError" @close="entityError = null" />
      <el-form label-position="top" @submit.prevent="submitEntityCreate">
        <el-form-item label="主体代码（唯一）" required>
          <el-input v-model="entityForm.code" maxlength="40" placeholder="如 E002" />
        </el-form-item>
        <el-form-item label="法定名称" required>
          <el-input v-model="entityForm.name" maxlength="180" />
        </el-form-item>
        <el-form-item label="登记号 legal_no（可选；响应默认掩码）">
          <el-input v-model="entityForm.legal_no" maxlength="64" placeholder="统一社会信用代码等，不在审计明文记录" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button :disabled="entitySaving" @click="entityDialog = false">取消</el-button>
        <el-button type="primary" :loading="entitySaving" data-test="submit-create-entity" @click="submitEntityCreate">登记主体</el-button>
      </template>
    </el-dialog>

    <ReasonDialog
      v-model="entityTransVisible"
      :title="entityTransAction === 'sm1501-1-a01' ? '停用签约主体' : '启用签约主体'"
      :action-label="entityTransAction === 'sm1501-1-a01' ? '确认停用主体' : '确认启用主体'"
      :target-summary="entityTransRow ? `${entityTransRow.name}（${entityTransRow.code}）` : ''"
      :impact-text="entityTransAction === 'sm1501-1-a01' ? '停用后不再供新单选择，历史合同、发票与对账保留原主体快照。若仍为默认主体或存在启用部门，服务端将拒绝。' : '启用后恢复该主体在业务中的可选范围。'"
      :danger="entityTransAction === 'sm1501-1-a01'"
      :reason-max="500"
      :submit="doEntityTrans"
      @success="loadAll"
    />
  </div>
</template>

<style scoped>
.company-layout {
  display: grid;
  grid-template-columns: 320px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}

.check-item {
  border-bottom: 1px solid var(--color-border);
  padding: 12px 0;
}

.check-item:last-child {
  border-bottom: none;
}

@media (max-width: 991px) {
  .company-layout {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
