<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { kbPerm } from '@/lib/knowledgeCatalog'
import {
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  formatKbDateTime,
  isUuid,
  kbStateLabel,
  normalizeKbDictRows,
  redactSensitiveText,
  scanSensitiveText,
  shortId,
  type KbDictOption,
} from '@/lib/knowledgeRules'
import {
  createTicketDraft,
  getKbRecord,
  listKbDictionary,
  listKbRecords,
  listKbSpaces,
  runKbAction,
  type KbRow,
} from '@/lib/apiKnowledge'
import { useSessionStore } from '@/stores/session'
import KbErrorAlert from '@/components/knowledge/KbErrorAlert.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import KbConfirmReasonDialog from '@/components/knowledge/KbConfirmReasonDialog.vue'

const session = useSessionStore()
const route = useRoute()
const router = useRouter()

const can006 = computed(() => session.can(kbPerm(6)))
const can050 = computed(() => session.can(kbPerm(50)))
const activeTab = ref(can006.value ? 'ticket' : 'import')

// ---------- Tab1：工单提炼（006） ----------
const spaces = ref<KbRow[]>([])
const spacesLoading = ref(false)
const spacesError = ref<unknown>(null)
const internalActiveSpaces = computed(() => spaces.value.filter((s) => s.active === true && s.kind === 'internal'))

const ticketOptions = ref<KbDictOption[]>([])
const ticketsLoading = ref(false)

const ticketId = ref('')
const targetSpaceId = ref('')
const summary = ref('')
const submitBusy = ref(false)
const submitError = ref<unknown>(null)
const createdDraft = ref<{ entry_id: string; revision_id: string } | null>(null)
const manualScanCount = ref(0)
const lastScanSummary = ref('')

const scanResult = computed(() => scanSensitiveText(summary.value))

function runManualScan() {
  manualScanCount.value += 1
  lastScanSummary.value = scanResult.value.hasSensitive
    ? `预检发现 ${scanResult.value.findings.length} 处疑似敏感信息（未回显完整敏感串）`
    : '预检未发现手机号、口令、密钥、网址域名或企业全称等敏感串'
}

function applyOneClickRedact() {
  const r = redactSensitiveText(summary.value)
  summary.value = r.text
  ElMessage.success(r.replacedCount > 0 ? `已掩码 ${r.replacedCount} 处疑似敏感内容，请人工核对后再提交` : '无需掩码')
}

async function loadSpaces() {
  spacesLoading.value = true
  spacesError.value = null
  try {
    const res = await listKbSpaces({}, { limit: 100 })
    spaces.value = res.items
    if (!targetSpaceId.value && internalActiveSpaces.value.length) {
      targetSpaceId.value = String(internalActiveSpaces.value[0]!.id)
    }
  } catch (err) {
    spacesError.value = err
    spaces.value = []
  } finally {
    spacesLoading.value = false
  }
}

async function loadClosedTickets() {
  if (!session.can('api.05.045')) return
  ticketsLoading.value = true
  try {
    const rows = await listKbDictionary('ticket_closed')
    ticketOptions.value = normalizeKbDictRows('ticket_closed', rows)
  } catch {
    ticketOptions.value = []
  } finally {
    ticketsLoading.value = false
  }
}

async function submitTicketDraft() {
  submitError.value = null
  createdDraft.value = null
  if (!isUuid(ticketId.value.trim())) {
    submitError.value = Object.assign(new Error('工单 ID（ticket_id）须为合法 UUID'), { code: 'LOCAL_VALIDATION', status: 0 })
    return
  }
  if (!isUuid(targetSpaceId.value)) {
    submitError.value = Object.assign(new Error('请选择目标内部空间（须启用且 kind=internal）'), { code: 'LOCAL_VALIDATION', status: 0 })
    return
  }
  submitBusy.value = true
  try {
    const res = await createTicketDraft({ ticket_id: ticketId.value.trim(), space_id: targetSpaceId.value, summary: summary.value })
    createdDraft.value = { entry_id: res.data.entry_id, revision_id: res.data.revision_id }
    ElMessage.success('内部知识草稿已生成（006，尚未发布）')
  } catch (err) {
    // 409 11_006_TICKET_OPEN / 422 11_006_REDACT_REQUIRED 原样保留 summary 文本
    submitError.value = err
  } finally {
    submitBusy.value = false
  }
}

function goEditDraft() {
  if (!createdDraft.value) return
  void router.push({ path: '/knowledge/entries', query: { entry_id: createdDraft.value.entry_id, revision_id: createdDraft.value.revision_id } })
}

watch(() => route.query.ticket_id, (v) => {
  if (typeof v === 'string' && v.trim()) {
    ticketId.value = v.trim()
    if (can006.value) activeTab.value = 'ticket'
  }
}, { immediate: true })

// ---------- Tab2：导入明细（050/064/037/038）；发起导入（007）受 B5-BLK-02 阻断禁用 ----------
const importFilters = reactive({ space_id: '', state: '' })
const localBatchNo = ref('')
const importRows = ref<KbRow[]>([])
const importLoading = ref(false)
const importError = ref<unknown>(null)
const importNav = ref(cursorNavInit())
const importHasMore = ref(false)
const importNextCursor = ref<string | null>(null)

const filteredImportRows = computed(() => {
  const b = localBatchNo.value.trim().toLowerCase()
  if (!b) return importRows.value
  return importRows.value.filter((r) => String(r.batch_no || '').toLowerCase().includes(b))
})

async function loadImportItems(reset = false) {
  if (!can050.value) return
  if (reset) importNav.value = cursorNavReset()
  importLoading.value = true
  importError.value = null
  try {
    const res = await listKbRecords('kb-import-item', {
      space_id: importFilters.space_id,
      state: importFilters.state,
    }, { limit: 20, cursor: importNav.value.current })
    importRows.value = res.items
    importHasMore.value = res.hasMore
    importNextCursor.value = res.nextCursor
  } catch (err) {
    importError.value = err
    importRows.value = []
  } finally {
    importLoading.value = false
  }
}

const importDetail = ref<KbRow | null>(null)
const importDetailError = ref<unknown>(null)

const importDetailPairs = computed(() => {
  if (!importDetail.value) return []
  return Object.entries(importDetail.value).filter(([, v]) => v === null || ['string', 'number', 'boolean'].includes(typeof v))
})

async function openImportDetail(row: KbRow) {
  importDetail.value = null
  importDetailError.value = null
  try {
    importDetail.value = (await getKbRecord('kb-import-item', String(row.id))).data
  } catch (err) {
    importDetailError.value = err
  }
}

const importActionKind = ref<'import.retry' | 'import.confirm' | null>(null)
const importActionRow = ref<KbRow | null>(null)
const importActionBusy = ref(false)
const importActionError = ref<unknown>(null)
const importDialogOpen = computed({ get: () => importActionKind.value !== null, set: (v: boolean) => { if (!v) importActionKind.value = null } })

function openImportAction(kind: 'import.retry' | 'import.confirm', row: KbRow) {
  importActionKind.value = kind
  importActionRow.value = row
  importActionError.value = null
}

async function onImportActionConfirm(payload: { reason: string; conclusion: string }) {
  if (!importActionKind.value || !importActionRow.value) return
  const kind = importActionKind.value
  const rowId = String(importActionRow.value.id)
  importActionBusy.value = true
  importActionError.value = null
  try {
    await runKbAction(kind, rowId, { reason: payload.reason, conclusion: payload.conclusion || undefined }, Number(importActionRow.value.row_version))
    importActionKind.value = null
    ElMessage.success(kind === 'import.retry' ? '已提交重试（037）' : '已逐项确认（038）')
    await loadImportItems(false)
    if (importDetail.value && String(importDetail.value.id) === rowId) await openImportDetail({ id: rowId })
  } catch (err) {
    // 失败保持弹窗与 reason/conclusion 草稿不丢（如 11_038_EVIDENCE）
    importActionError.value = err
  } finally {
    importActionBusy.value = false
  }
}

onMounted(() => {
  if (can006.value) {
    void loadSpaces()
    void loadClosedTickets()
  }
  if (can050.value) {
    if (!spaces.value.length) void loadSpaces()
    void loadImportItems(true)
  }
})
</script>

<template>
  <div class="page-container kb-ingest-page" data-test="kb-ingest-page">
    <h1 style="margin: 0; font-size: 24px">工单提炼与批量导入</h1>
    <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
      UI-11-03 · API-11-006/007（B5-BLK-02 阻断）/037/038/050/064 · 草稿不自动发布；敏感信息预检掩码后才可提炼
    </p>

    <el-tabs v-model="activeTab" style="margin-top: 16px">
      <el-tab-pane label="工单提炼（006）" name="ticket" :disabled="!can006">
        <div v-if="can006" data-test="kb-ticket-draft-tab">
          <div style="display: grid; grid-template-columns: minmax(320px, 1.1fr) minmax(280px, 1fr); gap: 16px; align-items: start">
            <div style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 16px; background: #fff">
              <h2 style="margin: 0 0 10px; font-size: 17px">已结案工单提炼为内部草稿</h2>
              <el-alert type="info" :closable="false" title="提炼结果仅写入「启用中（active=true）的内部（kind=internal）空间」并处于草稿（draft）状态，不会自动发布。" style="margin-bottom: 12px" />

              <KbErrorAlert v-if="spacesError" :error="spacesError" @refresh="loadSpaces" @close="spacesError = null" />
              <el-form label-position="top">
                <el-form-item label="已结案工单（可从下拉选择 closed 工单，或填写已知工单 UUID 由服务端校验结案状态）" required>
                  <div style="width: 100%">
                    <el-select
                      v-if="session.can('api.05.045')"
                      placeholder="从已结案工单下拉选择（status=closed）"
                      filterable
                      clearable
                      :loading="ticketsLoading"
                      style="width: 100%; margin-bottom: 6px"
                      data-test="kb-ticket-select"
                      @change="(v: string | undefined) => { if (v) ticketId = v }"
                    >
                      <el-option v-for="t in ticketOptions" :key="t.id" :label="t.label" :value="t.id" />
                    </el-select>
                    <el-input v-model="ticketId" placeholder="工单 ticket_id（UUID）" data-test="kb-ticket-id-input" />
                    <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 4px 0 0">
                      支持从链接带入 ticket_id；未结案工单提交将被后端拒绝（409 11_006_TICKET_OPEN「问题未解决」）。
                    </p>
                  </div>
                </el-form-item>

                <el-form-item label="目标内部空间（仅列出启用中的内部空间）" required>
                  <el-select v-model="targetSpaceId" :loading="spacesLoading" placeholder="选择内部空间" style="width: 100%" data-test="kb-ticket-space-select">
                    <el-option v-for="s in internalActiveSpaces" :key="String(s.id)" :label="`${s.name}（${s.code}）`" :value="String(s.id)" data-test="kb-ticket-space-option" />
                  </el-select>
                  <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 4px 0 0" data-test="kb-ticket-space-summary">
                    当前可选启用内部空间（{{ internalActiveSpaces.length }} 个）：{{ internalActiveSpaces.map((x) => String(x.name)).join('、') || '无' }}
                  </p>
                  <p v-if="!spacesLoading && !internalActiveSpaces.length" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230); margin: 4px 0 0">
                    未加载到启用中的内部空间（可能无 041 列表权限或无启用内部空间）。非内部或已停用空间不可作为提炼目标。
                  </p>
                </el-form-item>

                <el-form-item label="提炼摘要 summary（1～2000 字，建议按「问题现象 / 根因 / 处理步骤 / 预防建议」四段撰写）" required>
                  <el-input
                    v-model="summary"
                    type="textarea"
                    :rows="9"
                    maxlength="2000"
                    show-word-limit
                    placeholder="① 问题现象：…&#10;② 根因分析：…&#10;③ 处理步骤：…&#10;④ 预防建议：…&#10;（请勿填写手机号、密码、网址域名或客户公司全称）"
                    data-test="kb-ticket-summary"
                  />
                </el-form-item>

                <div style="display: flex; flex-wrap: wrap; gap: 8px">
                  <el-button size="small" data-test="kb-sensitive-scan-btn" @click="runManualScan">敏感信息预检</el-button>
                  <el-button size="small" type="warning" plain :disabled="!scanResult.hasSensitive" data-test="kb-redact-btn" @click="applyOneClickRedact">
                    一键掩码疑似敏感串
                  </el-button>
                  <el-button type="primary" :loading="submitBusy" data-test="kb-ticket-draft-submit" @click="submitTicketDraft">生成内部草稿（006）</el-button>
                </div>
              </el-form>
            </div>

            <div>
              <div style="border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 16px; background: #fff">
                <h3 style="margin: 0 0 8px; font-size: 15px">实时敏感预检结果</h3>
                <p v-if="manualScanCount" style="font-size: 12px; color: var(--el-text-color-secondary)" data-test="kb-scan-note">{{ lastScanSummary }}</p>
                <el-alert
                  v-if="!scanResult.hasSensitive"
                  type="success"
                  :closable="false"
                  title="当前摘要未命中敏感预检规则"
                  description="仍须由人工确认业务事实准确，且不得包含未公开客户资料。"
                  data-test="kb-sensitive-clean"
                />
                <template v-else>
                  <el-alert
                    type="warning"
                    :closable="false"
                    show-icon
                    title="检测到疑似敏感信息，提交前请掩码"
                    description="后端 looks_unredacted 会拦截口令/AKIA/密码=、11 位手机号、.com/.cn/.net/.org/http(s):// 网址、有限公司后缀等；此处仅展示掩码预览与行号，不回显完整敏感串。"
                    style="margin-bottom: 10px"
                    data-test="kb-sensitive-warning"
                  />
                  <ul style="margin: 0; padding-left: 18px; font-size: 13px; line-height: 1.9" data-test="kb-sensitive-findings">
                    <li v-for="(f, i) in scanResult.findings" :key="i" data-test="kb-sensitive-finding">
                      第 {{ f.line }} 行 · {{ f.label }} · 掩码预览：<code>{{ f.masked }}</code>
                    </li>
                  </ul>
                </template>
              </div>

              <KbErrorAlert
                v-if="submitError"
                :error="submitError"
                style="margin-top: 12px"
                @close="submitError = null"
              />

              <el-card v-if="createdDraft" shadow="never" style="margin-top: 12px" data-test="kb-draft-success-card">
                <template #header><strong>已生成内部知识草稿（draft，未自动发布）</strong></template>
                <p style="margin: 0 0 4px">entry_id：<span style="font-family: monospace">{{ createdDraft.entry_id }}</span></p>
                <p style="margin: 0 0 10px">revision_id：<span style="font-family: monospace">{{ createdDraft.revision_id }}</span></p>
                <el-button type="primary" size="small" data-test="kb-goto-edit-draft" @click="goEditDraft">前往编辑与送审（UI-11-02）</el-button>
              </el-card>
            </div>
          </div>
        </div>
      </el-tab-pane>

      <el-tab-pane label="批量导入与明细" name="import">
        <el-alert
          type="warning"
          :closable="false"
          show-icon
          style="margin-bottom: 12px"
          title="B5-BLK-02 附件基座未批准：上传、绑定与发起批量导入（007）全部阻断禁用"
          description="007 服务端要求 file_ids（非空 UUID 数组）指向 sys_file.status=ready 的文件。因当前未批准附件上传/绑定基座，本页面不伪造文件 UUID、不发起 007 请求，仅开放已有导入明细（050/064）的查看与状态处理。"
          data-test="kb-import-blk-alert"
        />
        <div style="display: flex; gap: 10px; margin-bottom: 16px; align-items: center; flex-wrap: wrap">
          <el-button disabled data-test="kb-import-upload-btn">上传/选择文件（B5-BLK-02 阻断）</el-button>
          <el-button type="primary" disabled data-test="kb-import-007-btn">发起批量导入（007 · 阻断禁用）</el-button>
          <span style="font-size: 12px; color: var(--el-text-color-secondary)">禁用原因：附件基座 B5-BLK-02 未批准，绝不传伪造 file_ids</span>
        </div>

        <template v-if="can050">
          <div style="display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin-bottom: 10px">
            <el-select v-model="importFilters.space_id" clearable placeholder="按空间筛选（050 白名单）" style="width: 240px" data-test="kb-import-space-filter" @change="() => loadImportItems(true)">
              <el-option v-for="s in spaces" :key="String(s.id)" :label="String(s.name)" :value="String(s.id)" />
            </el-select>
            <el-select v-model="importFilters.state" clearable placeholder="按状态筛选（050 白名单）" style="width: 220px" data-test="kb-import-state-filter" @change="() => loadImportItems(true)">
              <el-option label="待处理 pending" value="pending" />
              <el-option label="疑似重复 duplicate" value="duplicate" />
              <el-option label="待确认 verify" value="verify" />
              <el-option label="失败 failed" value="failed" />
              <el-option label="已完成 done" value="done" />
            </el-select>
            <el-input v-model="localBatchNo" clearable placeholder="按批次号本地过滤（仅过滤已加载页）" style="width: 280px" data-test="kb-import-batch-filter" />
            <el-button size="small" :loading="importLoading" @click="loadImportItems(false)">刷新列表</el-button>
          </div>
          <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 0 0 10px">
            说明：050 服务端筛选白名单为 space_id、state、file_id，不含 batch_no，因此批次号仅在当前已加载列表本地过滤，不向服务端发送非白名单参数。
          </p>

          <KbErrorAlert
            v-if="importError"
            :error="importError"
            @refresh="() => loadImportItems(false)"
            @retry="() => loadImportItems(false)"
            @reset-cursor="() => loadImportItems(true)"
            @reset-filter="importFilters.space_id = ''; importFilters.state = ''; loadImportItems(true)"
            @close="importError = null"
          />

          <div v-if="importLoading" style="padding: 20px 0">正在加载导入明细（050）…</div>
          <div v-else-if="!filteredImportRows.length" data-test="kb-import-empty">
            <EmptyBlock :description="importRows.length ? '当前批次号本地过滤无匹配明细（可清空批次号输入）' : '暂无可显示的导入明细'" />
          </div>

          <el-table v-else :data="filteredImportRows" size="small" border data-test="kb-import-table">
            <el-table-column label="批次号 batch_no" prop="batch_no" min-width="170" show-overflow-tooltip />
            <el-table-column label="明细 ID" min-width="120">
              <template #default="{ row }"><span style="font-family: monospace">{{ shortId(row.id) }}</span></template>
            </el-table-column>
            <el-table-column label="状态" width="150">
              <template #default="{ row }">{{ kbStateLabel(row.state) }}（{{ row.state }}）</template>
            </el-table-column>
            <el-table-column label="file_id" min-width="130">
              <template #default="{ row }"><span style="font-family: monospace">{{ shortId(row.file_id) }}</span></template>
            </el-table-column>
            <el-table-column label="更新时间（UTC+8）" min-width="170">
              <template #default="{ row }">{{ formatKbDateTime(row.updated_at) }}</template>
            </el-table-column>
            <el-table-column label="操作" min-width="260">
              <template #default="{ row }">
                <el-button v-if="session.can(kbPerm(64))" size="small" text type="primary" data-test="kb-import-detail-btn" @click="openImportDetail(row)">详情（064）</el-button>
                <el-button
                  v-if="String(row.state) === 'failed' && session.can(kbPerm(37))"
                  size="small" type="warning" plain data-test="kb-import-retry-btn" @click="openImportAction('import.retry', row)"
                >重试（037）</el-button>
                <el-button
                  v-if="['duplicate', 'verify'].includes(String(row.state)) && session.can(kbPerm(38))"
                  size="small" type="primary" plain data-test="kb-import-confirm-btn" @click="openImportAction('import.confirm', row)"
                >逐项确认（038）</el-button>
                <span v-if="String(row.state) === 'pending'" style="font-size: 12px; color: var(--el-text-color-secondary)" data-test="kb-import-pending-tip">排队处理中，暂不可确认</span>
              </template>
            </el-table-column>
          </el-table>

          <div style="display: flex; justify-content: space-between; margin-top: 10px; max-width: 260px">
            <el-button size="small" :disabled="!cursorNavCanPrev(importNav) || importLoading" @click="importNav = cursorNavPrev(importNav); loadImportItems(false)">上一页</el-button>
            <el-button size="small" :disabled="!importHasMore || importLoading" data-test="kb-import-page-next" @click="importNav = cursorNavNext(importNav, importNextCursor); loadImportItems(false)">下一页</el-button>
          </div>

          <KbErrorAlert v-if="importDetailError" :error="importDetailError" style="margin-top: 12px" @close="importDetailError = null" />
          <el-card v-if="importDetail" shadow="never" style="margin-top: 12px" data-test="kb-import-detail-card">
            <template #header>
              <div style="display: flex; justify-content: space-between">
                <strong>导入明细详情（064）</strong>
                <el-button size="small" text @click="importDetail = null">关闭</el-button>
              </div>
            </template>
            <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-bottom: 8px">
              详情接口实际下发字段如下（未下发的标题/正文不在页面伪造展示）：
            </div>
            <p v-for="[k, v] in importDetailPairs" :key="k" style="margin: 4px 0; font-size: 13px">
              <strong>{{ k }}</strong>：<span style="font-family: monospace">{{ v === null ? 'null' : String(v) }}</span>
            </p>
          </el-card>
        </template>
        <p v-else style="font-size: 13px; color: var(--el-text-color-secondary)">当前账号无导入明细列表权限（api.11.050）。</p>
      </el-tab-pane>
    </el-tabs>

    <KbConfirmReasonDialog
      v-model="importDialogOpen"
      :title="importActionKind === 'import.retry' ? '重试失败导入明细（037）' : '逐项确认导入明细（038）'"
      :need-conclusion="importActionKind === 'import.confirm'"
      :error="importActionError"
      :loading="importActionBusy"
      :object-label="importActionRow ? `批次 ${importActionRow.batch_no} / 状态 ${importActionRow.state}` : undefined"
      :impact-note="importActionKind === 'import.confirm' ? '038 服务端强制校验 conclusion（1～1000 字）且非重复项 payload 须含完整标题与正文，否则返回 422 11_038_EVIDENCE。提交失败时本弹窗与已填原因/结论保持保留。' : '037 仅 failed 状态明细可重试；请说明重试依据。'"
      @update:model-value="(v: boolean) => { if (!v) importActionKind = null }"
      @clear-error="importActionError = null"
      @confirm="onImportActionConfirm"
    />
  </div>
</template>
