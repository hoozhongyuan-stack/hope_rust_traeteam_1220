<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { kbPerm } from '@/lib/knowledgeCatalog'
import {
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  formatKbDateTime,
  kbStateLabel,
  shortId,
} from '@/lib/knowledgeRules'
import {
  getKbRecord,
  listKbRecords,
  resolveKbFeedback,
  runKbAction,
  type KbRow,
} from '@/lib/apiKnowledge'
import { ApiClientError } from '@/lib/http'
import { useSessionStore } from '@/stores/session'
import KbErrorAlert from '@/components/knowledge/KbErrorAlert.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import KbConfirmReasonDialog from '@/components/knowledge/KbConfirmReasonDialog.vue'

const session = useSessionStore()
const router = useRouter()

const activeTab = ref(session.can(kbPerm(54)) ? 'feedback' : 'usage')

// ---------- 反馈队列（054/068/040/011） ----------
const fbFilters = reactive({ state: '', usage_id: '', revision_id: '' })
const fbRows = ref<KbRow[]>([])
const fbLoading = ref(false)
const fbError = ref<unknown>(null)
const fbHasMore = ref(false)
const fbNextCursor = ref<string | null>(null)
const fbNav = ref(cursorNavInit())

const infoBannerError = ref<unknown>(null)
const drawerOpen = ref(false)
const drawerTab = ref('info')
const detailLoading = ref(false)
const selectedFeedbackId = ref<string | null>(null)
const feedbackDetail = ref<KbRow | null>(null)
const detailError = ref<unknown>(null)

const usageCard = ref<KbRow | null>(null)
const usageCardLoading = ref(false)
const usageCardError = ref<unknown>(null)

const resolveMode = ref<'revision' | 'merge'>('revision')
const revisionIdInput = ref('')
const mergedIdInput = ref('')
const resolveBusy = ref(false)
const resolveError = ref<unknown>(null)

// 按反馈 ID 保存的本地回复草稿：抽屉关闭、040 刷新、11_068_HIDDEN 或报错均不丢失
const replyDrafts = reactive<Record<string, string>>({})
const preservedDraftId = ref<string | null>(null)

const currentReply = computed<string>({
  get: () => (selectedFeedbackId.value ? (replyDrafts[selectedFeedbackId.value] ?? '') : ''),
  set: (val: string) => {
    if (selectedFeedbackId.value) replyDrafts[selectedFeedbackId.value] = val
  },
})

const preservedDraftText = computed(() => (preservedDraftId.value ? (replyDrafts[preservedDraftId.value] || '').trim() : ''))

const hasContentField = computed(() => Boolean(feedbackDetail.value && 'content' in feedbackDetail.value))
const contentDisplay = computed(() => {
  if (!feedbackDetail.value || !('content' in feedbackDetail.value)) return ''
  const c = feedbackDetail.value.content
  if (c === null || c === undefined || String(c) === '') return '（无文字说明：纯评分/快捷反馈，属正常提交）'
  return String(c)
})

const resolveGate = computed<{ allowed: boolean; reason: string }>(() => {
  const d = feedbackDetail.value
  if (!d) return { allowed: false, reason: '未加载反馈详情' }
  if (!session.can(kbPerm(11))) return { allowed: false, reason: '当前账号无办结权限（api.11.011）' }
  if (!('content' in d)) return { allowed: false, reason: '反馈原文未返回，为防止盲办结暂不可办结' }
  if (d.state !== 'processing') {
    return {
      allowed: false,
      reason: d.state === 'open' ? '反馈尚未认领（open）：请先在下方点击「认领反馈（040）」进入处理中后再办结' : `当前反馈状态为 ${d.state}（非处理中 processing），不可重复办结`,
    }
  }
  if (!session.me?.employee_id || d.owner_id !== session.me.employee_id) {
    return { allowed: false, reason: `仅当前认领处理人本人可办结（owner_id=${shortId(d.owner_id)}，您的 employee_id=${shortId(session.me?.employee_id)}）` }
  }
  return { allowed: true, reason: '' }
})

async function loadFeedback(reset = false) {
  if (!session.can(kbPerm(54))) return
  if (reset) fbNav.value = cursorNavReset()
  fbLoading.value = true
  fbError.value = null
  try {
    const res = await listKbRecords('kb-feedback', {
      state: fbFilters.state,
      usage_id: fbFilters.usage_id.trim(),
      revision_id: fbFilters.revision_id.trim(),
    }, { limit: 20, cursor: fbNav.value.current })
    fbRows.value = res.items
    fbHasMore.value = res.hasMore
    fbNextCursor.value = res.nextCursor
  } catch (err) {
    fbError.value = err
    fbRows.value = []
  } finally {
    fbLoading.value = false
  }
}

async function loadUsageCard(usageId: string) {
  usageCard.value = null
  usageCardError.value = null
  if (!session.can(kbPerm(67))) {
    usageCardError.value = { code: 'LOCAL_NO_067', status: 403, message: '当前账号无关联使用记录详情权限（api.11.067），仅影响使用记录卡片，不影响反馈正文查看。' }
    return
  }
  usageCardLoading.value = true
  try {
    usageCard.value = (await getKbRecord('kb-usage', usageId)).data
  } catch (err) {
    // 067 失败只显示在「关联使用记录」卡片内，绝不清空或遮蔽反馈正文 content
    usageCardError.value = err
  } finally {
    usageCardLoading.value = false
  }
}

async function openFeedback(row: KbRow) {
  const id = String(row.id)
  // 先清空上一条详情，绝不在抽屉中闪现他人正文
  feedbackDetail.value = null
  usageCard.value = null
  usageCardError.value = null
  detailError.value = null
  resolveError.value = null
  infoBannerError.value = null
  selectedFeedbackId.value = id
  drawerTab.value = 'info'
  drawerOpen.value = true
  detailLoading.value = true
  try {
    const res = await getKbRecord('kb-feedback', id)
    if (selectedFeedbackId.value !== id) return
    feedbackDetail.value = res.data
    revisionIdInput.value = String(res.data.revision_id || '')
    mergedIdInput.value = ''
    resolveMode.value = 'revision'
    if (res.data.usage_id) void loadUsageCard(String(res.data.usage_id))
  } catch (err) {
    // 失败一律先关闭抽屉并清空服务端详情缓存
    drawerOpen.value = false
    feedbackDetail.value = null
    usageCard.value = null
    detailError.value = null
    selectedFeedbackId.value = null

    const code = err instanceof ApiClientError ? err.code : (err as { code?: string })?.code
    const status = err instanceof ApiClientError ? err.status : (err as { status?: number })?.status
    if (status === 404 || code === '11_068_HIDDEN' || (code && /_HIDDEN$/.test(code))) {
      // 11_068_HIDDEN 属正常对象隔离非故障：info 提示、关抽屉清缓存、列表刷新第一页；保留用户未提交回复草稿供复制
      infoBannerError.value = err
      preservedDraftId.value = id
      fbRows.value = fbRows.value.filter((r) => String(r.id) !== id)
      await loadFeedback(true)
    } else {
      fbError.value = err
      preservedDraftId.value = null
    }
  } finally {
    detailLoading.value = false
  }
}

async function copyPreservedDraft() {
  const text = preservedDraftText.value
  if (!text) return
  try {
    await navigator.clipboard?.writeText(text)
    ElMessage.success('未提交的回复草稿已复制到剪贴板')
  } catch {
    ElMessage.info('当前浏览器限制自动复制，请手动选中文本复制（草稿文本已完整展示）')
  }
}

function goRevision(revisionId: unknown) {
  if (!revisionId) return
  void router.push({ path: '/knowledge/entries', query: { revision_id: String(revisionId) } })
}

const claimBusy = ref(false)
const claimError = ref<unknown>(null)
const claimDialogOpen = ref(false)
const claimTargetRv = ref(1)

async function onClaimConfirm(payload: { reason: string }) {
  if (!feedbackDetail.value) return
  claimBusy.value = true
  claimError.value = null
  try {
    await runKbAction('feedback.claim', String(feedbackDetail.value.id), { reason: payload.reason }, claimTargetRv.value)
    claimDialogOpen.value = false
    ElMessage.success('已认领反馈（040），状态进入处理中（processing）')
    // 重拉详情拿最新 row_version 与 owner_id，reply 草稿保存在 replyDrafts 不丢失
    const id = String(feedbackDetail.value.id)
    feedbackDetail.value = (await getKbRecord('kb-feedback', id)).data
    void loadFeedback(false)
  } catch (err) {
    claimError.value = err
  } finally {
    claimBusy.value = false
  }
}

async function submitResolve() {
  if (!resolveGate.value.allowed || !feedbackDetail.value) return
  resolveBusy.value = true
  resolveError.value = null
  const id = String(feedbackDetail.value.id)
  try {
    await resolveKbFeedback(id, {
      reply: currentReply.value,
      mode: resolveMode.value,
      revisionId: resolveMode.value === 'revision' ? revisionIdInput.value.trim() : null,
      mergedId: resolveMode.value === 'merge' ? mergedIdInput.value.trim() : null,
    }, Number(feedbackDetail.value.row_version))
    delete replyDrafts[id]
    ElMessage.success('反馈已办结（011）')
    drawerOpen.value = false
    feedbackDetail.value = null
    selectedFeedbackId.value = null
    await loadFeedback(false)
  } catch (err) {
    // 422 11_011_REVISION_NOT_APPROVED / 11_011_REVISION_INVALID / 11_011_MERGE_LOOP、409 11_011_GUARD 等失败时：
    // 服务端未办结（仍为 processing），前端保留抽屉、feedbackDetail.state 不变，并保留回复草稿与修订/合并输入
    resolveError.value = err
  } finally {
    resolveBusy.value = false
  }
}

// ---------- 使用记录（053/067） ----------
const usageFilters = reactive({ account_id: '', space_id: '' })
const usageRows = ref<KbRow[]>([])
const usageListLoading = ref(false)
const usageListError = ref<unknown>(null)
const usageHasMore = ref(false)
const usageNextCursor = ref<string | null>(null)
const usageNav = ref(cursorNavInit())
const usageStandaloneDetail = ref<KbRow | null>(null)
const usageStandaloneError = ref<unknown>(null)

async function loadUsages(reset = false) {
  if (!session.can(kbPerm(53))) return
  if (reset) usageNav.value = cursorNavReset()
  usageListLoading.value = true
  usageListError.value = null
  try {
    const res = await listKbRecords('kb-usage', {
      account_id: usageFilters.account_id.trim(),
      space_id: usageFilters.space_id.trim(),
    }, { limit: 20, cursor: usageNav.value.current })
    usageRows.value = res.items
    usageHasMore.value = res.hasMore
    usageNextCursor.value = res.nextCursor
  } catch (err) {
    usageListError.value = err
    usageRows.value = []
  } finally {
    usageListLoading.value = false
  }
}

async function openUsageRow(row: KbRow) {
  usageStandaloneDetail.value = null
  usageStandaloneError.value = null
  try {
    usageStandaloneDetail.value = (await getKbRecord('kb-usage', String(row.id))).data
  } catch (err) {
    usageStandaloneError.value = err
  }
}

const usageStandalonePairs = computed(() => {
  if (!usageStandaloneDetail.value) return []
  return Object.entries(usageStandaloneDetail.value).filter(([, v]) => v === null || ['string', 'number', 'boolean'].includes(typeof v))
})

onMounted(() => {
  if (session.can(kbPerm(54))) void loadFeedback(true)
  if (session.can(kbPerm(53))) void loadUsages(true)
})
</script>

<template>
  <div class="page-container kb-feedback-page" data-test="kb-feedback-page">
    <h1 style="margin: 0; font-size: 24px">检索反馈与纠错</h1>
    <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
      UI-11-05 · API-11-053/067 使用记录 · API-11-054/068/040/011 反馈处理 · 068 返回 11_068_HIDDEN 属正常隔离非故障
    </p>

    <!-- 11_068_HIDDEN 非故障 info 提示条 -->
    <KbErrorAlert
      v-if="infoBannerError"
      :error="infoBannerError"
      style="margin-top: 14px"
      @clear-hidden="infoBannerError = null"
      @close="infoBannerError = null"
    />

    <el-card v-if="preservedDraftId && preservedDraftText" shadow="never" style="margin-top: 12px" data-test="kb-preserved-reply-draft">
      <template #header><strong>您在该反馈上未提交的回复草稿（已为您保留，可手动复制）</strong></template>
      <pre style="white-space: pre-wrap; margin: 0 0 8px; font-size: 13px; font-family: inherit" data-test="kb-preserved-draft-text">{{ preservedDraftText }}</pre>
      <el-button size="small" data-test="kb-copy-preserved-draft" @click="copyPreservedDraft">复制草稿文本</el-button>
      <el-button size="small" text @click="preservedDraftId = null">收起提示</el-button>
    </el-card>

    <el-tabs v-model="activeTab" style="margin-top: 14px">
      <el-tab-pane label="反馈队列（054）" name="feedback" :disabled="!session.can(kbPerm(54))">
        <template v-if="session.can(kbPerm(54))">
          <div style="display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin-bottom: 12px">
            <el-select v-model="fbFilters.state" clearable placeholder="状态筛选（全部）" style="width: 180px" data-test="kb-fb-state-filter" @change="() => loadFeedback(true)">
              <el-option label="待认领 open" value="open" />
              <el-option label="处理中 processing" value="processing" />
              <el-option label="已办结 closed" value="closed" />
            </el-select>
            <el-input v-model="fbFilters.usage_id" clearable placeholder="usage_id 筛选（054 白名单）" style="width: 260px" />
            <el-input v-model="fbFilters.revision_id" clearable placeholder="revision_id 筛选（054 白名单）" style="width: 260px" />
            <el-button type="primary" plain size="default" @click="loadFeedback(true)">查询</el-button>
            <el-button text size="small" @click="fbFilters.state = ''; fbFilters.usage_id = ''; fbFilters.revision_id = ''; loadFeedback(true)">重置筛选</el-button>
          </div>

          <KbErrorAlert
            v-if="fbError"
            :error="fbError"
            @refresh="() => loadFeedback(false)"
            @retry="() => loadFeedback(false)"
            @reset-cursor="() => loadFeedback(true)"
            @reset-filter="fbFilters.state = ''; fbFilters.usage_id = ''; fbFilters.revision_id = ''; loadFeedback(true)"
            @close="fbError = null"
          />

          <div v-if="fbLoading" style="padding: 20px 0">正在加载反馈队列（054）…</div>
          <div v-else-if="!fbRows.length && !fbError" data-test="kb-fb-empty"><EmptyBlock description="暂无符合条件的反馈记录" /></div>

          <el-table v-else :data="fbRows" size="small" border data-test="kb-fb-table">
            <el-table-column label="类型" width="110">
              <template #default="{ row }">{{ row.kind === 'praise' ? '点赞 praise' : '纠错 correction' }}</template>
            </el-table-column>
            <el-table-column label="有帮助" width="90">
              <template #default="{ row }">{{ row.helpful ? '是' : '否' }}</template>
            </el-table-column>
            <el-table-column label="状态" width="120">
              <template #default="{ row }"><StatusPill :value="String(row.state)" :label="kbStateLabel(row.state)" /></template>
            </el-table-column>
            <el-table-column label="处理人（feedback_owner）" min-width="160">
              <template #default="{ row }">
                <span style="font-family: monospace; font-size: 12px">{{ row.feedback_owner ? (row.feedback_owner === session.me?.employee_id ? '本人（当前认领人）' : shortId(row.feedback_owner)) : '未认领' }}</span>
              </template>
            </el-table-column>
            <el-table-column label="到期时间（UTC+8）" min-width="175">
              <template #default="{ row }">{{ formatKbDateTime(row.due_at) }}</template>
            </el-table-column>
            <el-table-column label="操作" width="140">
              <template #default="{ row }">
                <el-button
                  v-if="session.can(kbPerm(68))"
                  size="small"
                  type="primary"
                  text
                  data-test="kb-fb-open-btn"
                  @click="openFeedback(row)"
                >查看处理（068）</el-button>
                <span v-else style="font-size: 12px; color: var(--el-text-color-secondary)">无 068 权限</span>
              </template>
            </el-table-column>
          </el-table>

          <div style="display: flex; justify-content: space-between; max-width: 240px; margin-top: 10px">
            <el-button size="small" :disabled="!cursorNavCanPrev(fbNav) || fbLoading" @click="fbNav = cursorNavPrev(fbNav); loadFeedback(false)">上一页</el-button>
            <el-button size="small" :disabled="!fbHasMore || fbLoading" @click="fbNav = cursorNavNext(fbNav, fbNextCursor); loadFeedback(false)">下一页</el-button>
          </div>
        </template>
      </el-tab-pane>

      <el-tab-pane label="使用记录（053）" name="usage" :disabled="!session.can(kbPerm(53))">
        <template v-if="session.can(kbPerm(53))">
          <el-alert type="info" :closable="false" title="字段如实说明" description="053 列表返回 id / account_id / space_id / updated_at / row_version；服务端未在列表下发 query_masked（检索词掩码），本页面不编造该列，点击「详情（067）」读取更多真实字段。" style="margin-bottom: 12px" />
          <div style="display: flex; flex-wrap: wrap; gap: 10px; margin-bottom: 12px">
            <el-input v-model="usageFilters.account_id" clearable placeholder="account_id（053 白名单）" style="width: 250px" />
            <el-input v-model="usageFilters.space_id" clearable placeholder="space_id（053 白名单）" style="width: 250px" />
            <el-button type="primary" plain @click="loadUsages(true)">查询</el-button>
          </div>
          <KbErrorAlert
            v-if="usageListError"
            :error="usageListError"
            @refresh="() => loadUsages(false)"
            @reset-cursor="() => loadUsages(true)"
            @reset-filter="usageFilters.account_id = ''; usageFilters.space_id = ''; loadUsages(true)"
            @close="usageListError = null"
          />
          <div v-if="!usageRows.length && !usageListLoading" data-test="kb-usage-empty"><EmptyBlock description="暂无使用记录" /></div>
          <el-table v-else :data="usageRows" size="small" border data-test="kb-usage-table">
            <el-table-column label="使用记录 ID" min-width="140">
              <template #default="{ row }"><span style="font-family: monospace">{{ shortId(row.id) }}</span></template>
            </el-table-column>
            <el-table-column label="account_id" min-width="140">
              <template #default="{ row }"><span style="font-family: monospace">{{ shortId(row.account_id) }}</span></template>
            </el-table-column>
            <el-table-column label="space_id" min-width="140">
              <template #default="{ row }"><span style="font-family: monospace">{{ shortId(row.space_id) }}</span></template>
            </el-table-column>
            <el-table-column label="updated_at（UTC+8）" min-width="180">
              <template #default="{ row }">{{ formatKbDateTime(row.updated_at) }}</template>
            </el-table-column>
            <el-table-column label="操作" width="120">
              <template #default="{ row }">
                <el-button v-if="session.can(kbPerm(67))" size="small" type="primary" text data-test="kb-usage-detail-btn" @click="openUsageRow(row)">详情（067）</el-button>
              </template>
            </el-table-column>
          </el-table>

          <KbErrorAlert v-if="usageStandaloneError" :error="usageStandaloneError" style="margin-top: 12px" @close="usageStandaloneError = null" />
          <el-card v-if="usageStandaloneDetail" shadow="never" style="margin-top: 12px" data-test="kb-usage-standalone-detail">
            <template #header>
              <div style="display: flex; justify-content: space-between"><strong>使用记录详情（067，按实际下发字段展示）</strong><el-button size="small" text @click="usageStandaloneDetail = null">关闭</el-button></div>
            </template>
            <p v-for="[k, v] in usageStandalonePairs" :key="k" style="margin: 4px 0; font-size: 13px">
              <strong>{{ k }}</strong>：<span style="font-family: monospace">{{ v === null ? 'null' : String(v) }}</span>
            </p>
          </el-card>
        </template>
      </el-tab-pane>
    </el-tabs>

    <!-- 068 反馈详情抽屉：内部仅 Tabs/Section，不嵌套 Drawer -->
    <el-drawer v-model="drawerOpen" title="反馈详情与处理（068 / 040 / 011）" size="660px" :teleported="false" data-test="kb-feedback-drawer">
      <div v-if="detailLoading" style="padding: 24px 0" data-test="kb-fb-detail-loading">正在加载反馈详情（068）…</div>
      <KbErrorAlert v-if="detailError" :error="detailError" @close="detailError = null" />

      <template v-if="feedbackDetail">
        <el-tabs v-model="drawerTab">
          <el-tab-pane label="反馈内容" name="info">
            <div style="margin-bottom: 10px; display: flex; gap: 8px; align-items: center; flex-wrap: wrap">
              <el-tag size="small" :type="feedbackDetail.kind === 'praise' ? 'success' : 'warning'">{{ feedbackDetail.kind === 'praise' ? '点赞' : '纠错' }}</el-tag>
              <StatusPill :value="String(feedbackDetail.state)" :label="kbStateLabel(feedbackDetail.state)" />
              <span style="font-size: 12px; color: var(--el-text-color-secondary)">有帮助：{{ feedbackDetail.helpful ? '是' : '否' }}</span>
              <span style="font-size: 12px; color: var(--el-text-color-secondary)">row_version：{{ feedbackDetail.row_version }}</span>
            </div>

            <div
              v-if="hasContentField"
              data-test="kb-feedback-content"
              style="white-space: pre-wrap; background: var(--el-fill-color-light); border-radius: 6px; padding: 12px; font-size: 14px; line-height: 1.7"
            >{{ contentDisplay }}</div>
            <el-alert
              v-else
              type="warning"
              :closable="false"
              title="反馈原文未返回"
              description="服务端 068 响应未包含 content 键。为防止盲办结，已禁用「办结（011）」按钮；原文不会用空串伪造。"
              style="margin-top: 8px"
              data-test="kb-feedback-content-missing"
            />

            <div style="margin-top: 12px; font-size: 13px; line-height: 1.9">
              <div>关联修订 revision_id：<span style="font-family: monospace">{{ feedbackDetail.revision_id || '—' }}</span></div>
              <div>关联使用 usage_id：<span style="font-family: monospace">{{ feedbackDetail.usage_id || '—' }}</span></div>
              <div>认领处理人 owner_id：<span style="font-family: monospace">{{ feedbackDetail.owner_id || '未认领' }}</span></div>
              <div>反馈到期 due_at：{{ formatKbDateTime(feedbackDetail.due_at) }}</div>
              <div v-if="feedbackDetail.reply !== null && feedbackDetail.reply !== undefined">已办结回复 reply：{{ feedbackDetail.reply }}</div>
            </div>

            <div style="margin-top: 12px">
              <el-button size="small" type="primary" plain data-test="kb-fb-goto-revision" @click="goRevision(feedbackDetail.revision_id)">跳转关联修订（UI-11-02）</el-button>
              <el-button
                v-if="feedbackDetail.state === 'open' && session.can(kbPerm(40))"
                size="small"
                type="warning"
                data-test="kb-fb-claim-btn"
                @click="claimTargetRv = Number(feedbackDetail.row_version); claimError = null; claimDialogOpen = true"
              >认领反馈（040）</el-button>
            </div>
          </el-tab-pane>

          <el-tab-pane label="关联使用记录（067）" name="usage">
            <!-- 067 错误只显示在此卡片内，绝不清除反馈正文 -->
            <div style="border: 1px solid var(--el-border-color-light); border-radius: 6px; padding: 12px" data-test="kb-feedback-usage-card">
              <div v-if="usageCardLoading" style="font-size: 13px">正在读取关联使用记录（067）…</div>
              <KbErrorAlert v-if="usageCardError" :error="usageCardError" :show-close="false" data-test="kb-feedback-usage-error" />
              <template v-if="usageCard">
                <p v-for="k in ['id', 'account_id', 'revision_id', 'space_id', 'site_id', 'action', 'hit_count', 'valid', 'created_at']" :key="k" style="margin: 4px 0; font-size: 13px">
                  <strong>{{ k }}</strong>：{{ k.includes('_at') ? formatKbDateTime(usageCard[k]) : String(usageCard[k] ?? '—') }}
                </p>
              </template>
            </div>
          </el-tab-pane>

          <el-tab-pane label="处理与办结（011）" name="resolve">
            <div v-if="!resolveGate.allowed" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230); margin-bottom: 10px" data-test="kb-resolve-disabled-reason">
              {{ resolveGate.reason }}
            </div>
            <el-form label-position="top" @submit.prevent>
              <el-form-item :label="`处理回复 reply（1～1000 字，${Array.from(currentReply).length}/1000）`" required>
                <el-input
                  v-model="currentReply"
                  type="textarea"
                  :rows="5"
                  maxlength="1000"
                  show-word-limit
                  placeholder="向提交人说明处理结果（草稿在报错或认领后保留不丢）"
                  data-test="kb-resolve-reply"
                />
              </el-form-item>

              <el-form-item label="办结方式（二选一，互斥提交 revision_id 或 merged_id）" required>
                <el-radio-group v-model="resolveMode" data-test="kb-resolve-mode">
                  <el-radio value="revision">关联已核准修订（revision_id）</el-radio>
                  <el-radio value="merge">合并到其他反馈（merged_id）</el-radio>
                </el-radio-group>
              </el-form-item>

              <el-form-item v-if="resolveMode === 'revision'" label="已核准修订 ID（revision_id）" required>
                <el-input v-model="revisionIdInput" placeholder="填写已核准的修订 UUID" data-test="kb-resolve-revision-id" />
              </el-form-item>
              <el-form-item v-else label="合并目标反馈 ID（merged_id，不能是自身或形成合并环）" required>
                <el-input v-model="mergedIdInput" placeholder="填写其他反馈的 UUID" data-test="kb-resolve-merged-id" />
              </el-form-item>

              <el-button
                type="primary"
                :disabled="!resolveGate.allowed || resolveBusy"
                :loading="resolveBusy"
                data-test="kb-resolve-submit"
                @click="submitResolve"
              >办结反馈（011）</el-button>
            </el-form>

            <p
              v-if="resolveError && feedbackDetail.state === 'processing'"
              style="margin: 12px 0 0; font-size: 12px; color: var(--el-text-color-secondary)"
              data-test="kb-resolve-state-keep"
            >当前反馈仍为「{{ kbStateLabel(feedbackDetail.state) }}（{{ feedbackDetail.state }}）」，本次提交未生效、未办结；已填写的回复与修订 ID / 合并 ID 均已保留。</p>

            <KbErrorAlert
              v-if="resolveError"
              :error="resolveError"
              style="margin-top: 12px"
              @close="resolveError = null"
            />
          </el-tab-pane>
        </el-tabs>
      </template>
    </el-drawer>

    <KbConfirmReasonDialog
      v-model="claimDialogOpen"
      title="认领反馈（040）"
      label="认领说明（reason ≤500）"
      :error="claimError"
      :loading="claimBusy"
      impact-note="认领后反馈状态变为「处理中（processing）」，owner_id 记为您本人（org_employee.id）；只有您本人可办结。"
      confirm-label="确认认领"
      @clear-error="claimError = null"
      @confirm="onClaimConfirm"
    />
  </div>
</template>
