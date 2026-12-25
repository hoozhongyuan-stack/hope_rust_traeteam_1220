<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import { listRecords, uploadControlledFile, fetchControlledFile, cmsB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { paginate } from '@/lib/collection'
import { enumLabel, str, type Row } from '@/lib/b2Types'
import { ElMessage } from 'element-plus'

const ctx = provideB2Context()
const media = ref<Row[]>([])
const refs = ref<Row[]>([])
// sys-file / sys-upload 未在通用 map_resource 中注册（无全量文件列表接口），仅展示本会话真实上传回执
const sessionFiles = ref<Array<{ fileId: string; name: string; size: number; mime: string; time: string }>>([])
const lookupFileId = ref('')
const loading = ref(true)
const error = ref<unknown>(null)

const folderFilter = ref('')
const keyword = ref('')
const page = ref(1)
const pageSize = ref(20)

const uploadVisible = ref(false)
const uploadInputKey = ref(0)
const uploading = ref(false)
const uploadProgress = ref('')
const uploadError = ref('')
const lastUploadedFileId = ref('')
const lastUploadedName = ref('')

const refsDrawer = ref(false)
const refsTarget = ref<Row | null>(null)

const ALLOWED_MIMES = ['text/plain', 'text/csv', 'application/pdf', 'image/png', 'image/jpeg', 'application/json', 'application/octet-stream']

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return media.value.filter((m) => {
    if (folderFilter.value && str(m, 'folder') !== folderFilter.value) return false
    if (kw && !`${str(m, 'name')} ${str(m, 'alt_text')}`.toLowerCase().includes(kw)) return false
    return true
  })
})
const paged = computed(() => paginate(filtered.value, page.value, pageSize.value))
const folders = computed(() => Array.from(new Set(media.value.map((m) => str(m, 'folder')).filter(Boolean))))
const currentRefs = computed(() => {
  if (!refsTarget.value) return []
  const mid = str(refsTarget.value, 'id')
  return refs.value.filter((r) => str(r, 'media_id') === mid)
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('cms-media', () => listRecords('cms-media'), (r) => (media.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('cms-media-ref', () => listRecords('cms-media-ref'), (r) => (refs.value = r)),
    ])
  } finally {
    loading.value = false
  }
}
onMounted(loadAll)

function openUpload() {
  uploadError.value = ''
  uploadProgress.value = ''
  uploadInputKey.value += 1
  uploadVisible.value = true
}

async function onFileSelected(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  uploadError.value = ''
  if (!ALLOWED_MIMES.includes(file.type || 'application/octet-stream')) {
    uploadError.value = `MIME 类型 ${file.type || '(空)'} 不在服务端允许白名单（422 15_007_MEDIA），未发送上传请求`
    return
  }
  if (file.size <= 0) {
    uploadError.value = '空文件不可上传'
    return
  }
  uploading.value = true
  uploadProgress.value = '第 1 步 / 共 2 步：申请上传会话（API-15-007）…'
  try {
    // 使用 runAction 守卫 'file.upload'
    const res = await ctx.runAction('file.upload', () => uploadControlledFile(file, 'cms_media'), {
      onSuccess: async () => {
        await loadAll()
      },
    })
    if (res) {
      lastUploadedFileId.value = res.fileId
      lastUploadedName.value = file.name
      sessionFiles.value = [
        { fileId: res.fileId, name: file.name, size: file.size, mime: file.type || 'application/octet-stream', time: new Date().toLocaleTimeString('zh-CN', { hour12: false }) },
        ...sessionFiles.value,
      ]
      uploadProgress.value = `上传核验完成（API-15-008）：status=ready，file_id=${res.fileId}`
    } else {
      uploadProgress.value = ''
    }
  } catch (err) {
    uploadError.value = err instanceof Error ? err.message : String(err)
    uploadProgress.value = ''
  } finally {
    uploading.value = false
  }
}

async function downloadFile(fileId: string, name: string) {
  try {
    const { blob, filename } = await fetchControlledFile(fileId)
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = filename || name || fileId
    document.body.appendChild(a)
    a.click()
    a.remove()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
    ElMessage.success('已通过逐次鉴权接口下载文件（服务端已写下载审计）')
  } catch (err) {
    ElMessage.error(err instanceof Error ? err.message : '下载失败（403 权限拒绝或文件不可用）')
  }
}

function copyId(text: string) {
  if (navigator.clipboard?.writeText) {
    void navigator.clipboard.writeText(text).then(() => ElMessage.success('已复制 ID 到剪贴板（可用于 logo_id 等合法引用）'))
  } else {
    ElMessage.info(`请手动复制：${text}`)
  }
}

function openRefs(row: Row) {
  refsTarget.value = row
  refsDrawer.value = true
}

// ---------------- POST /staff/media 登记可复用素材（API-01-017） ----------------
const mediaFormOpen = ref(false)
const mediaFormSaving = ref(false)
const mediaFormError = ref('')
const mediaForm = ref({ file_id: '', folder: '通用素材', name: '', alt_text: '' })

function openRegisterMedia(prefillFileId = '', prefillName = '') {
  mediaForm.value = {
    file_id: prefillFileId || lastUploadedFileId.value || '',
    folder: '通用素材',
    name: prefillName || lastUploadedName.value || '',
    alt_text: '',
  }
  mediaFormError.value = ''
  mediaFormOpen.value = true
}

async function submitRegisterMedia() {
  mediaFormError.value = ''
  const f = mediaForm.value
  if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(f.file_id.trim())) {
    mediaFormError.value = 'file_id 必须为合法 UUID（须为本账号真实上传完成核验的文件）'
    return
  }
  if (!f.folder.trim() || !f.name.trim()) {
    mediaFormError.value = '素材目录 folder 与素材名称 name 必填'
    return
  }
  mediaFormSaving.value = true
  try {
    await ctx.runAction('media.create', () =>
      cmsB2Api.createMedia({
        file_id: f.file_id.trim(),
        folder: f.folder.trim(),
        name: f.name.trim(),
        ...(f.alt_text.trim() ? { alt_text: f.alt_text.trim() } : {}),
      }), {
        throwOnError: true,
        onSuccess: async () => {
          mediaFormOpen.value = false
          uploadVisible.value = false
          ElMessage.success('素材已登记到 cms_media（state=active，初始 row_version=1）')
          await loadAll()
        },
      })
  } catch (err) {
    mediaFormError.value = err instanceof Error ? err.message : String(err)
  } finally {
    mediaFormSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="素材中心"
      ui-code="UI-01-19"
      description="公开素材与私密附件分权：员工上传会话经 SHA-256 摘要核验后落受控私有文件（sys_file security_class=private），下载逐次鉴权写审计"
    >
      <template #breadcrumb>员工 PC 后台 / 官网管理 / 素材中心</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="media.create" label="登记素材到 cms_media" plain test-id="open-register-media-btn" @click="openRegisterMedia('')" />
        <ActionButton rule-id="file.upload" label="上传受控文件（API-15-007/008）" test-id="open-upload-btn" @click="openUpload" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G05', 'B2-FE-G14']" />

    <!-- 受控文件上传回执与按 file_id 下载核验 -->
    <div class="panel">
      <div class="panel-title">
        <span>本次会话上传回执与受控下载核验（P0-3 A 文件基座）</span>
        <span class="muted" style="font-size: 12px">sys_file/sys_upload 未纳入通用列表映射（404），不伪造全量文件库；私有附件分级 private，下载逐次鉴权写审计</span>
      </div>
      <div class="query-bar" style="margin-bottom: 12px">
        <el-input v-model="lookupFileId" class="mono" placeholder="输入已知 file_id（UUID）执行逐次鉴权下载核验" style="width: 380px" data-test="lookup-file-id" />
        <ActionButton rule-id="file.download" label="按 file_id 受控下载核验" :disabled-reason="!lookupFileId.trim() ? '请输入 file_id' : ''" test-id="lookup-download-btn" @click="downloadFile(lookupFileId.trim(), lookupFileId.trim())" />
      </div>
      <el-table :data="sessionFiles" size="small" row-key="fileId">
        <el-table-column prop="name" label="上传文件名（本会话真实回执）" min-width="200" />
        <el-table-column label="MIME / 分级" min-width="180"><template #default="{ row }">{{ row.mime }} · private</template></el-table-column>
        <el-table-column prop="size" label="字节数" width="100" />
        <el-table-column label="核验状态" width="110"><template #default><StatusPill value="ready" label="ready 已核验" /></template></el-table-column>
        <el-table-column label="上传回执时间" width="110"><template #default="{ row }">{{ row.time }}</template></el-table-column>
        <el-table-column label="操作" width="210" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px">
              <ActionButton rule-id="file.download" label="受控下载" link :test-id="`download-file-${row.fileId}`" @click="downloadFile(row.fileId, row.name)" />
              <el-button size="small" link @click="copyId(row.fileId)">复制 file_id</el-button>
            </div>
          </template>
        </el-table-column>
      </el-table>
      <div v-if="!sessionFiles.length" class="muted" style="font-size: 12px; padding: 8px 0">本次会话尚未上传文件；点击右上角「上传受控文件」进行真实上传、SHA-256 摘要核验与回下载闭环。</div>
    </div>

    <!-- cms_media 台账 -->
    <div class="panel">
      <div class="panel-title">
        <span>可复用素材台账（cms_media）</span>
        <ActionButton rule-id="media.create" label="登记素材" size="small" type="primary" plain test-id="register-media-inline-btn" @click="openRegisterMedia('')" />
      </div>
      <div class="query-bar">
        <el-select v-model="folderFilter" clearable placeholder="全部目录 folder" class="small" style="width: 180px" @change="page = 1">
          <el-option v-for="f in folders" :key="f" :label="f" :value="f" />
        </el-select>
        <el-input v-model="keyword" clearable placeholder="搜索素材名称或 ALT" @input="page = 1" />
        <el-tooltip content="标签编辑与版权录入接口未提供（TBD-15 / B2-FE-G05）" placement="top"><span><el-button disabled>编辑标签/版权</el-button></span></el-tooltip>
        <el-tooltip content="素材替换（保旧版）接口未定义（TBD-15）" placement="top"><span><el-button disabled>替换素材</el-button></span></el-tooltip>
      </div>
      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table v-if="paged.items.length || loading" :data="paged.items" v-loading="loading" row-key="id">
        <el-table-column prop="name" label="素材名称" min-width="160" />
        <el-table-column prop="folder" label="目录" width="130" />
        <el-table-column label="状态" width="100"><template #default="{ row }"><StatusPill :value="row.state" :label="enumLabel(row.state)" /></template></el-table-column>
        <el-table-column label="标签 tags" min-width="140"><template #default="{ row }">{{ Array.isArray(row.tags) && row.tags.length ? row.tags.join('、') : '未设置（编辑接口待补）' }}</template></el-table-column>
        <el-table-column label="版权说明" min-width="160"><template #default="{ row }">{{ row.copyright_note || '未登记（TBD-15）' }}</template></el-table-column>
        <el-table-column label="操作" width="260" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px">
              <el-button size="small" link type="primary" @click="openRefs(row)">引用明细</el-button>
              <el-tooltip :content="currentRefs.length ? '' : '回收接口 API-01-068 未挂载（B2-FE-G05）'" placement="top">
                <span><el-button size="small" type="danger" plain disabled>回收素材</el-button></span>
              </el-tooltip>
            </div>
          </template>
        </el-table-column>
      </el-table>
      <EmptyBlock
        v-else
        :filter-empty="Boolean(folderFilter || keyword) && media.length > 0"
        description="cms_media 素材登记表暂无记录（上传文件后可一键登记到 cms_media，或用「登记素材到 cms_media」输入已上传 file_id 登记）。"
        :can-create="ctx.canDo('file.upload')"
        create-label="上传受控文件"
        @clear="folderFilter = ''; keyword = ''"
        @create="openUpload"
      />
      <div v-if="filtered.length" class="pager-bar">
        <el-pagination v-model:current-page="page" v-model:page-size="pageSize" :total="filtered.length" :page-sizes="[20, 40, 50]" layout="total, sizes, prev, pager, next" />
      </div>
    </div>

    <el-dialog v-model="uploadVisible" title="上传受控文件（真实两步核验）" width="560px" data-test="upload-dialog">
      <el-alert type="info" :closable="false" show-icon title="安全分级默认 private · 支持格式白名单" description="支持 text/plain、text/csv、application/pdf、image/png、image/jpeg、application/json、application/octet-stream。流程：申请会话 → 计算 SHA-256 与 base64 内容提交核验 → 服务端校验长度与摘要后落 sys_file(status=ready)。" style="margin-bottom: 14px" />
      <div v-if="uploadError" class="field-error-msg" role="alert" data-test="upload-error">{{ uploadError }}</div>
      <input :key="uploadInputKey" type="file" data-test="file-input" :disabled="uploading" style="display: block; margin: 12px 0" @change="onFileSelected" />
      <div v-if="uploading || uploadProgress" class="muted" style="margin-top: 8px" data-test="upload-progress">{{ uploadProgress }}</div>
      <div v-if="lastUploadedFileId" class="panel" style="margin-top: 14px; background: #f3fbf5">
        <div><strong>已核验就绪：</strong>{{ lastUploadedName }}</div>
        <div class="mono" style="margin-top: 4px">file_id = {{ lastUploadedFileId }}</div>
        <div class="actions-row" style="margin-top: 8px">
          <el-button size="small" @click="copyId(lastUploadedFileId)">复制 file_id</el-button>
          <ActionButton rule-id="file.download" label="立即受控下载验证" plain @click="downloadFile(lastUploadedFileId, lastUploadedName)" />
          <ActionButton rule-id="media.create" label="登记到素材中心（API-01-017）" type="primary" test-id="register-last-uploaded-btn" @click="openRegisterMedia(lastUploadedFileId, lastUploadedName)" />
        </div>
      </div>
      <template #footer>
        <el-button @click="uploadVisible = false">关闭</el-button>
      </template>
    </el-dialog>

    <el-drawer v-model="refsDrawer" :title="`素材引用明细 · ${str(refsTarget, 'name')}`" size="640px">
      <el-table :data="currentRefs" size="small" border>
        <el-table-column label="引用类型（有且仅有一个外键）" min-width="200">
          <template #default="{ row }">{{ row.page_version_id ? '页面装修版本' : row.content_version_id ? '内容版本' : row.template_id ? '模板' : '未知' }}</template>
        </el-table-column>
        <el-table-column label="引用位置 slot" width="110"><template #default="{ row }">{{ row.slot || '—' }}</template></el-table-column>
        <el-table-column label="引用目标 ID" min-width="200"><template #default="{ row }"><span class="mono">{{ row.page_version_id || row.content_version_id || row.template_id }}</span></template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!currentRefs.length" description="当前无引用记录（服务端回收前置仍须以「无生效引用」把关）" />
    </el-drawer>

    <el-dialog v-model="mediaFormOpen" title="登记素材到 cms_media（API-01-017，POST /staff/media）" width="540px" data-test="register-media-dialog">
      <el-alert type="info" :closable="false" show-icon title="登记边界" description="file_id 须为当前操作账号本人所有且已核验的文件；同一 file_id 全局仅可登记一次（重复返回 422 01_017_MEDIA）。登记后进入 cms_media（state=active）。" style="margin-bottom: 12px" />
      <div v-if="mediaFormError" class="field-error-msg" role="alert" data-test="register-media-error">{{ mediaFormError }}</div>
      <el-form label-position="top" @submit.prevent="submitRegisterMedia">
        <el-form-item label="文件 ID file_id（UUID）" required><el-input v-model="mediaForm.file_id" class="mono" data-test="media-file-id-input" /></el-form-item>
        <el-form-item label="素材目录 folder（1~512 字）" required><el-input v-model="mediaForm.folder" maxlength="512" data-test="media-folder-input" /></el-form-item>
        <el-form-item label="素材名称 name（1~180 字）" required><el-input v-model="mediaForm.name" maxlength="180" data-test="media-name-input" /></el-form-item>
        <el-form-item label="替代文本 alt_text（可选，≤512 字）"><el-input v-model="mediaForm.alt_text" maxlength="512" data-test="media-alt-input" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="mediaFormOpen = false">取消</el-button>
        <ActionButton rule-id="media.create" label="提交素材登记" :loading="mediaFormSaving" test-id="submit-register-media" @click="submitRegisterMedia" />
      </template>
    </el-dialog>
  </div>
</template>
