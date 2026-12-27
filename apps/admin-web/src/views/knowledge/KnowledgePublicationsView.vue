<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import { kbPerm } from '@/lib/knowledgeCatalog'
import {
  KB_DICT_SPECS,
} from '@/lib/knowledgeCatalog'
import {
  beijingToday,
  cursorNavCanPrev,
  cursorNavInit,
  cursorNavNext,
  cursorNavPrev,
  cursorNavReset,
  formatKbDateTime,
  isUuid,
  kbStateLabel,
  normalizeKbDictRows,
  reviewUrgency,
  sanitizeKbHtml,
  shortId,
  targetKeyOf,
  type KbDictOption,
} from '@/lib/knowledgeRules'
import {
  getKbEditorView,
  getKbRecord,
  getKbSpace,
  listKbDictionary,
  listKbRecords,
  publishKbRevision,
  revokeKbPublication,
  runKbAction,
  type KbRow,
} from '@/lib/apiKnowledge'
import { useSessionStore } from '@/stores/session'
import { useKnowledgeStore } from '@/stores/knowledge'
import KbErrorAlert from '@/components/knowledge/KbErrorAlert.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import KbConfirmReasonDialog from '@/components/knowledge/KbConfirmReasonDialog.vue'


const session = useSessionStore()
const knowledgeStore = useKnowledgeStore()
const route = useRoute()

const activeTab = ref(session.can(kbPerm(48)) || !session.can(kbPerm(49)) ? 'pub' : 'review')

// ---------- Tab A：分目标发布 ----------
const pubFilters = reactive({ state: '', entry_id: '', revision_id: typeof route.query.revision_id === 'string' ? route.query.revision_id : '' })
const pubs = ref<KbRow[]>([])
const pubLoading = ref(false)
const pubError = ref<unknown>(null)
const pubHasMore = ref(false)
const pubNextCursor = ref<string | null>(null)
const pubNav = ref(cursorNavInit())

async function loadPubs(reset = false) {
  if (!session.can(kbPerm(48))) return
  if (reset) pubNav.value = cursorNavReset()
  pubLoading.value = true
  pubError.value = null
  try {
    const res = await listKbRecords('kb-publication', {
      state: pubFilters.state,
      entry_id: pubFilters.entry_id.trim(),
      revision_id: pubFilters.revision_id.trim(),
    }, { limit: 20, cursor: pubNav.value.current })
    pubs.value = res.items
    pubHasMore.value = res.hasMore
    pubNextCursor.value = res.nextCursor
  } catch (err) {
    pubError.value = err
    pubs.value = []
  } finally {
    pubLoading.value = false
  }
}

// 009 发起发布表单（平铺内联卡片，保留目标列表与参数）
const publishPanelOpen = ref(false)
const publishBusy = ref(false)
const publishError = ref<unknown>(null)
const pubRevIdInput = ref(pubFilters.revision_id || '')
const pubRevMeta = ref<KbRow | null>(null)
const pubRevMetaError = ref<unknown>(null)
const pubRevSpaceKind = ref<string | undefined>(undefined)
const pubRevRvInput = ref<number | null>(null)
const pubSpaceKindChecked = ref(false)
const pubStartsAt = ref<string | Date>('')
const pubEndsAt = ref<string | Date>('')
const pubTargets = ref<Array<{ site_id: string; customer_id: string; project_id: string }>>([
  { site_id: '', customer_id: '', project_id: '' },
])
const publishResultItems = ref<KbRow[] | null>(null)

// 目标字典下拉
const dictLoading = reactive<Record<string, boolean>>({ site: false, customer: false, project: false })
const dictOptions = reactive<Record<string, KbDictOption[]>>({ site: [], customer: [], project: [] })

async function loadTargetDicts() {
  for (const kind of ['site', 'customer', 'project']) {
    const spec = KB_DICT_SPECS[kind]!
    if (!session.can(spec.perm)) continue
    dictLoading[kind] = true
    try {
      const rows = await listKbDictionary(kind)
      dictOptions[kind] = normalizeKbDictRows(kind, rows)
    } catch {
      dictOptions[kind] = []
    } finally {
      dictLoading[kind] = false
    }
  }
}

function openPublishPanel(revisionId = '') {
  publishPanelOpen.value = true
  publishError.value = null
  publishResultItems.value = null
  if (revisionId) pubRevIdInput.value = revisionId
  if (!pubStartsAt.value) pubStartsAt.value = new Date(Date.now() + 60_000).toISOString()
}

async function inspectPubRevision() {
  pubRevMeta.value = null
  pubRevMetaError.value = null
  pubRevSpaceKind.value = undefined
  pubSpaceKindChecked.value = false
  const rid = pubRevIdInput.value.trim()
  if (!isUuid(rid)) {
    pubRevMetaError.value = Object.assign(new Error('修订 ID（revision_id）须为合法 UUID'), { code: 'LOCAL_VALIDATION', status: 0 })
    return
  }
  try {
    const res = await getKbRecord('kb-revision', rid)
    pubRevMeta.value = res.data
    pubRevRvInput.value = Number(res.data.row_version || 1)
    if (res.data.entry_id) {
      try {
        const entry = (await getKbRecord('kb-entry', String(res.data.entry_id))).data
        if (entry.space_id) {
          const space = (await getKbSpace(String(entry.space_id))).data
          pubRevSpaceKind.value = String(space.kind || '')
          pubSpaceKindChecked.value = true
        }
      } catch { /* 无 057/055 权限时由后端 009 校验空间投放规则 */ }
    }
  } catch (err) {
    pubRevMetaError.value = err
  }
}

function addTargetRow() {
  pubTargets.value.push({ site_id: '', customer_id: '', project_id: '' })
}
function removeTargetRow(idx: number) {
  if (pubTargets.value.length <= 1) {
    pubTargets.value = [{ site_id: '', customer_id: '', project_id: '' }]
  } else {
    pubTargets.value.splice(idx, 1)
  }
}

const nonEmptyTargets = computed(() => pubTargets.value
  .map((t) => {
    const o: Record<string, string> = {}
    if (t.site_id.trim()) o.site_id = t.site_id.trim()
    if (t.customer_id.trim()) o.customer_id = t.customer_id.trim()
    if (t.project_id.trim()) o.project_id = t.project_id.trim()
    return o
  })
  .filter((o) => Object.keys(o).length > 0))

const publishAllActive = computed(() => {
  if (!publishResultItems.value) return false
  return publishResultItems.value.length > 0 && publishResultItems.value.every((it) => it.state === 'active')
})
const publishSomeActive = computed(() => {
  if (!publishResultItems.value) return false
  return publishResultItems.value.some((it) => it.state === 'active') && !publishAllActive.value
})

async function submitPublish() {
  publishError.value = null
  publishResultItems.value = null
  publishBusy.value = true
  try {
    const rid = pubRevIdInput.value.trim()
    if (!isUuid(rid)) throw Object.assign(new Error('修订 ID 须为合法 UUID'), { code: 'LOCAL_VALIDATION', status: 0 })
    let rv = pubRevRvInput.value
    // 若未读 058 且允许读取，先自动补读一次修订详情拿 row_version
    if ((!rv || rv < 1) && session.can(kbPerm(58))) {
      const meta = (await getKbRecord('kb-revision', rid)).data
      rv = Number(meta.row_version || 0)
      pubRevMeta.value = meta
      pubRevRvInput.value = rv
    }
    if (!rv || rv < 1) {
      throw Object.assign(new Error('缺少修订 row_version（009 If-Match）：请填写已核实的修订版本号，或在有 058 权限时点击「读取修订」获取'), { code: 'LOCAL_VALIDATION', status: 0 })
    }
    const res = await publishKbRevision(rid, {
      targets: nonEmptyTargets.value,
      startsAt: pubStartsAt.value as string | Date,
      endsAt: pubEndsAt.value || null,
      spaceKind: pubRevSpaceKind.value,
    }, rv)
    const data = res.data as Record<string, unknown>
    publishResultItems.value = Array.isArray(data.items) ? (data.items as KbRow[]) : [{ publication_id: rid, state: 'accepted' }]
    // 新发布生效会自动撤回同 target_key 旧 active 发布（相当于旧版本撤下），清理前端缓存正文
    knowledgeStore.invalidateAll('分目标发布（009）更新了生效发布，同目标旧发布已自动撤回，清空旧正文缓存')
    ElMessage.success('发布事务执行完成')
    await loadPubs(true)
  } catch (err) {
    // 整个事务回滚：保留目标列表和参数供修改
    publishError.value = err
  } finally {
    publishBusy.value = false
  }
}

// 062 详情与 010/033
const pubDrawerOpen = ref(false)
const pubDetail = ref<KbRow | null>(null)
const pubDetailError = ref<unknown>(null)
const pubActionType = ref<'revoke' | 'retry' | null>(null)
const pubActionBusy = ref(false)
const pubActionError = ref<unknown>(null)
const pubActionDialogOpen = computed({ get: () => pubActionType.value !== null, set: (v: boolean) => { if (!v) pubActionType.value = null } })

async function openPubDetail(row: KbRow) {
  pubDrawerOpen.value = true
  pubDetail.value = null
  pubDetailError.value = null
  try {
    pubDetail.value = (await getKbRecord('kb-publication', String(row.id))).data
  } catch (err) {
    pubDetailError.value = err
  }
}

async function onPubActionConfirm(payload: { reason: string }) {
  if (!pubDetail.value || !pubActionType.value) return
  const kind = pubActionType.value
  const id = String(pubDetail.value.id)
  pubActionBusy.value = true
  pubActionError.value = null
  try {
    if (kind === 'revoke') {
      await revokeKbPublication(id, payload.reason, Number(pubDetail.value.row_version))
      knowledgeStore.invalidateAll('发布已撤回（010），前端立即清空正文缓存并刷新列表')
      ElMessage.success('发布已撤回（010）')
    } else {
      await runKbAction('publication.retry', id, { reason: payload.reason }, Number(pubDetail.value.row_version))
      knowledgeStore.invalidateAll('失败发布重试（033）执行成功，生效目标已更新')
      ElMessage.success('已重试发布（033）')
    }
    pubActionType.value = null
    pubDrawerOpen.value = false
    pubDetail.value = null
    await loadPubs(false)
  } catch (err) {
    // 失败保留原因输入与抽屉内容，不静默关闭
    pubActionError.value = err
  } finally {
    pubActionBusy.value = false
  }
}

function republishFromRow(row: KbRow) {
  pubDrawerOpen.value = false
  pubRevIdInput.value = String(row.revision_id || '')
  pubRevMeta.value = null
  pubRevRvInput.value = null
  openPublishPanel(pubRevIdInput.value)
}

// ---------- Tab B：周期复核 ----------
const reviewFilter = reactive({ state: 'pending', revision_id: '', owner_id: '' })
const reviewRows = ref<KbRow[]>([])
const reviewLoading = ref(false)
const reviewError = ref<unknown>(null)
const reviewHasMore = ref(false)
const reviewNextCursor = ref<string | null>(null)
const reviewNav = ref(cursorNavInit())
const todayStr = ref(beijingToday(new Date().toISOString()))

const selectedReviewRow = ref<KbRow | null>(null)
const reviewDetail = ref<KbRow | null>(null)
const reviewDetailError = ref<unknown>(null)
const reviewBodyView = ref<{ title: string; html: string } | null>(null)
const reviewBodyError = ref<unknown>(null)
const reviewBodyLoading = ref(false)

async function loadReviews(reset = false) {
  if (!session.can(kbPerm(49))) return
  if (reset) reviewNav.value = cursorNavReset()
  reviewLoading.value = true
  reviewError.value = null
  try {
    const res = await listKbRecords('kb-review', {
      state: reviewFilter.state,
      revision_id: reviewFilter.revision_id.trim(),
      owner_id: reviewFilter.owner_id.trim(),
    }, { limit: 20, cursor: reviewNav.value.current })
    reviewRows.value = res.items
    reviewHasMore.value = res.hasMore
    reviewNextCursor.value = res.nextCursor
  } catch (err) {
    reviewError.value = err
    reviewRows.value = []
  } finally {
    reviewLoading.value = false
  }
}

async function openReviewDetail(row: KbRow) {
  selectedReviewRow.value = row
  reviewDetail.value = null
  reviewDetailError.value = null
  reviewBodyView.value = null
  reviewBodyError.value = null
  const detailTask = session.can(kbPerm(63))
    ? getKbRecord('kb-review', String(row.id)).then((r) => { reviewDetail.value = r.data }).catch((e) => { reviewDetailError.value = e })
    : Promise.resolve().then(() => { reviewDetail.value = row })
  await detailTask
  const revId = String((reviewDetail.value || row).revision_id || '')
  if (revId && session.can(kbPerm(72))) {
    reviewBodyLoading.value = true
    try {
      const ed = await getKbEditorView(revId)
      // 若用户在加载期间切换了复核行，不覆盖新行正文
      if (String(selectedReviewRow.value?.id) !== String(row.id)) return
      reviewBodyView.value = { title: ed.data.title, html: sanitizeKbHtml(ed.data.body) }
    } catch (err) {
      if (String(selectedReviewRow.value?.id) !== String(row.id)) return
      reviewBodyView.value = null
      reviewBodyError.value = err
    } finally {
      reviewBodyLoading.value = false
    }
  } else if (!session.can(kbPerm(72))) {
    reviewBodyError.value = Object.assign(new Error('当前账号无 072 编辑视图权限，未能读取复核正文'), { code: 'LOCAL_NO_072', status: 403 })
  }
}

const reviewIsOwner = computed(() => Boolean(reviewDetail.value && session.me?.employee_id && reviewDetail.value.owner_id === session.me.employee_id))
const reviewIsPending = computed(() => reviewDetail.value?.state === 'pending')
const reviewOwnerReason = computed(() => {
  if (!reviewDetail.value) return ''
  if (!reviewIsPending.value) return `当前复核状态为「${kbStateLabel(reviewDetail.value.state)}」，仅待处理（pending）复核可执行 034/035/036`
  if (!reviewIsOwner.value) return `非本人负责复核（owner_id 为 ${shortId(reviewDetail.value.owner_id)}，当前员工 ${shortId(session.me?.employee_id)}），仅可查看，不能代办`
  return ''
})

const reviewActionKey = ref<'review.pass' | 'review.revise' | 'review.remove' | null>(null)
const reviewActionBusy = ref(false)
const reviewActionError = ref<unknown>(null)
const reviewDialogOpen = computed({ get: () => reviewActionKey.value !== null, set: (v: boolean) => { if (!v) reviewActionKey.value = null } })

async function onReviewActionConfirm(payload: { reason: string; conclusion: string }) {
  if (!reviewActionKey.value || !reviewDetail.value) return
  const kind = reviewActionKey.value
  const id = String(reviewDetail.value.id)
  reviewActionBusy.value = true
  reviewActionError.value = null
  try {
    await runKbAction(kind, id, { reason: payload.reason, conclusion: payload.conclusion || undefined }, Number(reviewDetail.value.row_version))
    reviewActionKey.value = null
    ElMessage.success(kind === 'review.pass' ? '复核已通过（034，不自动解除发布）' : kind === 'review.revise' ? '已提交「要求修订」（035，将生成修订待办）' : '已执行下架（036）')
    if (kind === 'review.remove') {
      // 下架撤下该修订全部发布，立即清空已加载复核正文与跨页缓存，绝不回填
      reviewBodyView.value = null
      knowledgeStore.invalidateAll('复核下架（036）已撤回发布并触发索引失效，前端清空正文缓存')
    }
    await loadReviews(false)
    if (selectedReviewRow.value) {
      const freshRow = reviewRows.value.find((r) => String(r.id) === id)
      if (freshRow && session.can(kbPerm(63))) {
        reviewDetail.value = (await getKbRecord('kb-review', id)).data
      } else if (freshRow) {
        reviewDetail.value = freshRow
      } else if (session.can(kbPerm(63))) {
        reviewDetail.value = (await getKbRecord('kb-review', id)).data
      }
    }
  } catch (err) {
    reviewActionError.value = err
  } finally {
    reviewActionBusy.value = false
  }
}

onMounted(() => {
  if (session.can(kbPerm(48))) {
    void loadPubs(true)
    void loadTargetDicts()
  }
  if (session.can(kbPerm(49))) void loadReviews(true)
})
</script>

<template>
  <div class="page-container kb-publications-page" data-test="kb-publications-page">
    <h1 style="margin: 0; font-size: 24px">知识发布与复核</h1>
    <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
      UI-11-04 · API-11-009/010/033/048/062 分目标发布 · API-11-034/035/036/049/063 周期复核（按期到期提醒由服务端生成）
    </p>

    <el-tabs v-model="activeTab" style="margin-top: 16px">
      <!-- Tab A：分目标发布 -->
      <el-tab-pane label="分目标发布" name="pub" :disabled="!session.can(kbPerm(48))">
        <div style="display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin-bottom: 12px">
          <el-select v-model="pubFilters.state" clearable placeholder="发布状态（048 白名单）" style="width: 210px" data-test="kb-pub-state-filter" @change="() => loadPubs(true)">
            <el-option label="生效 active" value="active" />
            <el-option label="待生效 pending" value="pending" />
            <el-option label="失败 failed" value="failed" />
            <el-option label="已撤回 revoked" value="revoked" />
            <el-option label="已过期 expired" value="expired" />
          </el-select>
          <el-input v-model="pubFilters.entry_id" placeholder="entry_id 筛选（可选）" style="width: 250px" data-test="kb-pub-entry-filter" />
          <el-input v-model="pubFilters.revision_id" placeholder="revision_id 筛选（可选）" style="width: 250px" data-test="kb-pub-revision-filter" />
          <el-button @click="loadPubs(true)">查询</el-button>
          <el-button
            v-if="session.can(kbPerm(9))"
            type="primary"
            data-test="kb-publish-panel-open"
            @click="publishPanelOpen ? (publishPanelOpen = false) : openPublishPanel()"
          >{{ publishPanelOpen ? '收起发布表单' : '发起发布（009）' }}</el-button>
        </div>

        <!-- 009 内联平铺发布表单 -->
        <el-card v-if="publishPanelOpen && session.can(kbPerm(9))" shadow="never" style="margin-bottom: 16px" data-test="kb-publish-form-card">
          <template #header><strong>发起分目标发布（009）· 单事务原子生效，非整单共享状态</strong></template>
          <el-alert type="info" :closable="false" title="009 在同一事务内逐目标插入 pending 并执行状态机 pending → active；任一目标失败整个事务回滚并返回错误信封，页面按服务端返回的 data.items 或错误提示如实展示。同目标旧 active 发布会自动撤回。" style="margin-bottom: 12px" />

          <el-form label-position="top" @submit.prevent>
            <div style="display: flex; gap: 8px; align-items: flex-start; flex-wrap: wrap">
              <el-form-item label="已核准修订 ID（revision_id）" required style="flex: 1; min-width: 280px; margin-bottom: 8px">
                <el-input v-model="pubRevIdInput" placeholder="填写已核准修订 UUID" data-test="kb-pub-rev-input" />
              </el-form-item>
              <el-form-item label=" " style="margin-bottom: 8px">
                <el-button :disabled="!session.can(kbPerm(58))" data-test="kb-pub-inspect-btn" @click="inspectPubRevision">
                  {{ session.can(kbPerm(58)) ? '读取修订详情（058）' : '无 058 权限' }}
                </el-button>
              </el-form-item>
            </div>

            <KbErrorAlert v-if="pubRevMetaError" :error="pubRevMetaError" style="margin-bottom: 8px" @close="pubRevMetaError = null" />
            <div v-if="pubRevMeta" style="margin-bottom: 10px; font-size: 13px; background: var(--el-fill-color-light); padding: 8px 10px; border-radius: 6px" data-test="kb-pub-rev-meta">
              修订 V{{ pubRevMeta.revision }}《{{ pubRevMeta.title }}》 · 状态：<strong :style="{ color: pubRevMeta.state === 'approved' ? '#16794c' : '#cf1322' }">{{ kbStateLabel(pubRevMeta.state) }}</strong>
              <span v-if="pubRevMeta.state !== 'approved'" style="color: var(--el-color-danger); margin-left: 8px">（非 approved 状态不可发布，服务端将拒绝 11_009_KB_UNAPPROVED）</span>
              <div v-if="pubSpaceKindChecked">所属空间类型：{{ pubRevSpaceKind }}（内部空间不可客户/公开投放）</div>
            </div>

            <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 12px">
              <el-form-item label="修订 row_version（009 If-Match 必填；无 058 权限时可按已核实值填写）" required>
                <el-input-number v-model="pubRevRvInput" :min="1" :step="1" style="width: 100%" data-test="kb-pub-rev-rv" />
              </el-form-item>
              <el-form-item label="投放开始时间 starts_at" required>
                <el-date-picker v-model="pubStartsAt" type="datetime" placeholder="选择开始时间" style="width: 100%" data-test="kb-pub-starts-at" />
              </el-form-item>
            </div>
            <el-form-item label="投放结束时间 ends_at（可选，须晚于 starts_at；无结束时间则长期有效）">
              <el-date-picker v-model="pubEndsAt" type="datetime" placeholder="长期有效" style="width: 320px" data-test="kb-pub-ends-at" />
            </el-form-item>

            <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px">投放目标列表 targets（仅准 site_id / customer_id / project_id，组合去重；project_id 必须同时含 customer_id）</div>
            <div
              v-for="(t, idx) in pubTargets"
              :key="idx"
              style="border: 1px solid var(--el-border-color-lighter); border-radius: 6px; padding: 10px; margin-bottom: 8px"
              data-test="kb-pub-target-row"
            >
              <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 6px">
                <span style="font-size: 12px; color: var(--el-text-color-secondary)">目标 #{{ idx + 1 }} · 预览键：<code>{{ targetKeyOf({ site_id: t.site_id || null, customer_id: t.customer_id || null, project_id: t.project_id || null }) || '待填写' }}</code></span>
                <el-button size="small" text type="danger" @click="removeTargetRow(idx)">移除该目标</el-button>
              </div>
              <div style="display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px">
                <div>
                  <div style="font-size: 12px; margin-bottom: 3px">站点 site_id</div>
                  <el-select v-if="dictOptions.site.length" v-model="t.site_id" filterable clearable placeholder="下拉选择站点" size="small" style="width: 100%; margin-bottom: 4px" data-test="kb-target-site-select">
                    <el-option v-for="o in dictOptions.site" :key="o.id" :label="o.label" :value="o.id" />
                  </el-select>
                  <el-input v-model="t.site_id" placeholder="site_id（可选）" size="small" data-test="kb-target-site-input" />
                </div>
                <div>
                  <div style="font-size: 12px; margin-bottom: 3px">客户 customer_id</div>
                  <el-select v-if="dictOptions.customer.length" v-model="t.customer_id" filterable clearable placeholder="下拉选择客户" size="small" style="width: 100%; margin-bottom: 4px" data-test="kb-target-customer-select">
                    <el-option v-for="o in dictOptions.customer" :key="o.id" :label="o.label" :value="o.id" />
                  </el-select>
                  <el-input v-model="t.customer_id" placeholder="customer_id（可选）" size="small" data-test="kb-target-customer-input" />
                </div>
                <div>
                  <div style="font-size: 12px; margin-bottom: 3px">项目 project_id</div>
                  <el-select v-if="dictOptions.project.length" v-model="t.project_id" filterable clearable placeholder="下拉选择项目" size="small" style="width: 100%; margin-bottom: 4px" data-test="kb-target-project-select">
                    <el-option v-for="o in dictOptions.project" :key="o.id" :label="o.label" :value="o.id" />
                  </el-select>
                  <el-input v-model="t.project_id" placeholder="project_id（可选）" size="small" data-test="kb-target-project-input" />
                </div>
              </div>
            </div>

            <div style="display: flex; align-items: center; flex-wrap: wrap; gap: 14px; margin-bottom: 10px">
              <el-button size="small" @click="addTargetRow">+ 添加投放目标</el-button>
              <span style="font-size: 12px; color: var(--el-color-danger)" data-test="kb-asset-right-disabled">资产 asset_id / 权益 right_id：模块 07 未开放（禁用，不会发送）</span>
            </div>

            <el-button type="primary" :loading="publishBusy" data-test="kb-publish-submit" @click="submitPublish">提交发布（009）</el-button>
          </el-form>

          <KbErrorAlert
            v-if="publishError"
            :error="publishError"
            style="margin-top: 12px"
            @refresh="() => { if (session.can(kbPerm(58)) && pubRevIdInput.trim()) inspectPubRevision(); publishError = null }"
            @close="publishError = null"
          />

          <div v-if="publishResultItems" style="margin-top: 12px" data-test="kb-publish-result">
            <el-alert
              v-if="publishAllActive"
              type="success"
              :closable="false"
              title="发布成功：所有目标均已生效（active）"
              style="margin-bottom: 8px"
              data-test="kb-publish-all-success"
            />
            <el-alert
              v-else-if="publishSomeActive"
              type="warning"
              :closable="false"
              title="部分目标已生效、部分未生效"
              description="页面按服务端逐目标结果渲染；若有失败目标可在下方列表点击「失败重试（033）」，只重试剩余失败项，不重放已成功项。"
              style="margin-bottom: 8px"
              data-test="kb-publish-partial"
            />
            <div
              v-for="(it, i) in publishResultItems"
              :key="i"
              style="display: flex; justify-content: space-between; align-items: center; border: 1px solid var(--el-border-color-lighter); border-radius: 6px; padding: 8px 12px; margin-bottom: 6px; font-size: 13px"
              data-test="kb-publish-result-item"
            >
              <span>目标：<code>{{ it.target_key || targetKeyOf(it as never) }}</code></span>
              <span>状态：<strong :data-state="String(it.state)">{{ kbStateLabel(it.state) }}（{{ it.state }}）</strong></span>
            </div>
          </div>
        </el-card>

        <KbErrorAlert
          v-if="pubError"
          :error="pubError"
          @refresh="() => loadPubs(false)"
          @retry="() => loadPubs(false)"
          @reset-cursor="() => loadPubs(true)"
          @reset-filter="pubFilters.state = ''; pubFilters.entry_id = ''; pubFilters.revision_id = ''; loadPubs(true)"
          @close="pubError = null"
        />

        <div v-if="!session.can(kbPerm(48))" style="font-size: 13px; color: var(--el-text-color-secondary)">当前账号无发布列表权限（api.11.048）。</div>
        <div v-else-if="pubLoading" style="padding: 16px 0">正在加载发布列表（048）…</div>
        <div v-else-if="!pubs.length && !pubError" data-test="kb-pub-empty">
          <EmptyBlock description="暂无符合条件的发布记录" />
        </div>

        <el-table v-else-if="session.can(kbPerm(48))" :data="pubs" size="small" border data-test="kb-pub-table">
          <el-table-column label="投放目标 target_key" min-width="240" show-overflow-tooltip>
            <template #default="{ row }"><span style="font-family: monospace; font-size: 12px">{{ row.target_key }}</span></template>
          </el-table-column>
          <el-table-column label="状态" width="130">
            <template #default="{ row }"><StatusPill :value="String(row.state)" :label="kbStateLabel(row.state)" /></template>
          </el-table-column>
          <el-table-column label="开始时间（UTC+8）" min-width="170">
            <template #default="{ row }">{{ formatKbDateTime(row.starts_at) }}</template>
          </el-table-column>
          <el-table-column label="结束时间（UTC+8）" min-width="170">
            <template #default="{ row }">{{ row.ends_at ? formatKbDateTime(row.ends_at) : '长期' }}</template>
          </el-table-column>
          <el-table-column label="row_version" prop="row_version" width="100" />
          <el-table-column label="操作" width="120">
            <template #default="{ row }">
              <el-button v-if="session.can(kbPerm(62))" size="small" type="primary" text data-test="kb-pub-detail-btn" @click="openPubDetail(row)">详情（062）</el-button>
              <span v-else style="font-size: 12px">无 062 权限</span>
            </template>
          </el-table-column>
        </el-table>

        <div v-if="session.can(kbPerm(48))" style="display: flex; justify-content: space-between; max-width: 240px; margin-top: 10px">
          <el-button size="small" :disabled="!cursorNavCanPrev(pubNav) || pubLoading" @click="pubNav = cursorNavPrev(pubNav); loadPubs(false)">上一页</el-button>
          <el-button size="small" :disabled="!pubHasMore || pubLoading" @click="pubNav = cursorNavNext(pubNav, pubNextCursor); loadPubs(false)">下一页</el-button>
        </div>
      </el-tab-pane>

      <!-- Tab B：周期复核 -->
      <el-tab-pane label="周期复核" name="review" :disabled="!session.can(kbPerm(49))">
        <div style="display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin-bottom: 12px">
          <el-select v-model="reviewFilter.state" clearable placeholder="复核状态（默认 pending）" style="width: 200px" data-test="kb-review-state-filter" @change="() => loadReviews(true)">
            <el-option label="待处理 pending" value="pending" />
            <el-option label="已通过 passed" value="passed" />
            <el-option label="要求修订 revise" value="revise" />
            <el-option label="已下架 removed" value="removed" />
          </el-select>
          <el-input v-model="reviewFilter.revision_id" placeholder="revision_id 筛选（049 白名单）" style="width: 250px" />
          <el-button @click="loadReviews(true)">查询</el-button>
          <span style="font-size: 12px; color: var(--el-text-color-secondary)">默认筛选 pending；日期按北京时间自然日比较，不自动顺延</span>
        </div>

        <KbErrorAlert
          v-if="reviewError"
          :error="reviewError"
          @refresh="() => loadReviews(false)"
          @retry="() => loadReviews(false)"
          @reset-cursor="() => loadReviews(true)"
          @reset-filter="reviewFilter.state = 'pending'; reviewFilter.revision_id = ''; reviewFilter.owner_id = ''; loadReviews(true)"
          @close="reviewError = null"
        />

        <div style="display: grid; grid-template-columns: minmax(360px, 1fr) minmax(360px, 1.2fr); gap: 16px; align-items: start">
          <div style="background: #fff; border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 12px">
            <div v-if="reviewLoading" style="padding: 16px">加载复核列表中…</div>
            <div v-else-if="!reviewRows.length && !reviewError" data-test="kb-review-empty"><EmptyBlock :description="reviewFilter.state === 'pending' ? '暂无待处理（pending）复核事项' : '当前筛选无复核事项'" /></div>
            <div
              v-for="r in reviewRows"
              :key="String(r.id)"
              data-test="kb-review-row"
              :style="{ padding: '10px 12px', border: '1px solid', borderRadius: '6px', marginBottom: '8px', cursor: 'pointer', borderColor: selectedReviewRow?.id === r.id ? 'var(--el-color-primary)' : 'var(--el-border-color-lighter)' }"
              @click="openReviewDetail(r)"
            >
              <div style="display: flex; justify-content: space-between; align-items: center">
                <strong style="font-size: 13px">复核单 {{ shortId(r.id) }}</strong>
                <StatusPill :value="String(r.state)" :label="kbStateLabel(r.state)" />
              </div>
              <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 4px">
                到期日 {{ r.due_on }} ·
                <span :style="{ color: reviewUrgency(r.due_on, todayStr).status.startsWith('overdue') ? '#cf1322' : reviewUrgency(r.due_on, todayStr).status === 'due_soon' ? '#b88230' : 'inherit' }" data-test="kb-review-urgency">
                  {{ reviewUrgency(r.due_on, todayStr).label }}
                </span>
                · 负责人 {{ r.owner_id === session.me?.employee_id ? '是我' : shortId(r.owner_id) }}
              </div>
            </div>
          </div>

          <div style="background: #fff; border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 14px">
            <div v-if="!reviewDetail" style="color: var(--el-text-color-secondary)" data-test="kb-review-no-selection">点击左侧复核项查看关联正文与复核操作（063/072）。</div>
            <template v-else>
              <div style="display: flex; justify-content: space-between; align-items: center">
                <strong>复核详情（063）· {{ kbStateLabel(reviewDetail.state) }}</strong>
                <span style="font-size: 12px; color: var(--el-text-color-secondary)">row_version={{ reviewDetail.row_version }}</span>
              </div>
              <p style="font-size: 12px; color: var(--el-text-color-secondary)">
                到期 {{ reviewDetail.due_on }} · 提前提醒日 {{ reviewDetail.remind_on || '—' }} · revision_id：<span style="font-family: monospace">{{ reviewDetail.revision_id }}</span>
              </p>
              <KbErrorAlert v-if="reviewDetailError" :error="reviewDetailError" style="margin-top: 8px" @close="reviewDetailError = null" />

              <!-- 关联正文 072 -->
              <div style="border: 1px solid var(--el-border-color-lighter); border-radius: 6px; padding: 10px 12px; margin: 10px 0" data-test="kb-review-body-box">
                <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px">关联修订正文（072）</div>
                <div v-if="reviewBodyLoading" style="font-size: 13px">正在读取正文…</div>
                <template v-else-if="reviewBodyView">
                  <h4 style="margin: 0 0 8px" data-test="kb-review-body-title">{{ reviewBodyView.title }}</h4>
                  <div class="kb-prose" style="font-size: 13px; line-height: 1.65; max-height: 280px; overflow: auto" data-test="kb-review-body-html" v-html="reviewBodyView.html" />
                </template>
                <div v-else data-test="kb-review-body-unreadable" style="font-size: 13px; color: var(--el-color-danger); line-height: 1.6">
                  未能读取关联正文，为防止盲审已禁用「复核通过（034）」。你仍可根据下架判断或联系修订负责人处理后执行「下架（036）」。
                </div>
              </div>
              <KbErrorAlert v-if="reviewBodyError" :error="reviewBodyError" style="margin-bottom: 8px" @close="reviewBodyError = null" />

              <div v-if="reviewOwnerReason" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230); margin-bottom: 8px" data-test="kb-review-owner-reason">
                {{ reviewOwnerReason }}
              </div>

              <div style="display: flex; flex-wrap: wrap; gap: 8px">
                <el-button
                  v-if="session.can(kbPerm(34))"
                  type="success"
                  size="small"
                  :disabled="!reviewIsPending || !reviewIsOwner || !reviewBodyView"
                  data-test="review-pass-btn"
                  @click="reviewActionError = null; reviewActionKey = 'review.pass'"
                >复核通过（034）</el-button>
                <el-button
                  v-if="session.can(kbPerm(35))"
                  type="warning"
                  size="small"
                  :disabled="!reviewIsPending || !reviewIsOwner"
                  data-test="review-revise-btn"
                  @click="reviewActionError = null; reviewActionKey = 'review.revise'"
                >要求修订（035）</el-button>
                <el-button
                  v-if="session.can(kbPerm(36))"
                  type="danger"
                  plain
                  size="small"
                  :disabled="!reviewIsPending || !reviewIsOwner"
                  data-test="review-remove-btn"
                  @click="reviewActionError = null; reviewActionKey = 'review.remove'"
                >下架内容（036）</el-button>
              </div>

              <KbErrorAlert
                v-if="reviewActionError"
                :error="reviewActionError"
                style="margin-top: 10px"
                @refresh="() => selectedReviewRow && openReviewDetail(selectedReviewRow)"
                @close="reviewActionError = null"
              />
            </template>
          </div>
        </div>
      </el-tab-pane>
    </el-tabs>

    <!-- 062 发布详情抽屉（内部不嵌套抽屉） -->
    <el-drawer v-model="pubDrawerOpen" title="发布详情（062）" size="600px" :teleported="false" data-test="kb-pub-drawer">
      <KbErrorAlert v-if="pubDetailError" :error="pubDetailError" @close="pubDetailError = null" />
      <template v-if="pubDetail">
        <el-descriptions :column="1" border size="small">
          <el-descriptions-item label="状态"><StatusPill :value="String(pubDetail.state)" :label="kbStateLabel(pubDetail.state)" /></el-descriptions-item>
          <el-descriptions-item label="target_key"><span style="font-family: monospace; word-break: break-all">{{ pubDetail.target_key }}</span></el-descriptions-item>
          <el-descriptions-item label="site_id"><span style="font-family: monospace">{{ pubDetail.site_id || '—' }}</span></el-descriptions-item>
          <el-descriptions-item label="customer_id"><span style="font-family: monospace">{{ pubDetail.customer_id || '—' }}</span></el-descriptions-item>
          <el-descriptions-item label="project_id"><span style="font-family: monospace">{{ pubDetail.project_id || '—' }}</span></el-descriptions-item>
          <el-descriptions-item label="资产 asset_id"><span data-test="kb-pub-asset-na">—（模块 07 未开放）</span></el-descriptions-item>
          <el-descriptions-item label="权益 right_id"><span data-test="kb-pub-right-na">—（模块 07 未开放）</span></el-descriptions-item>
          <el-descriptions-item label="生效窗口（UTC+8）">{{ formatKbDateTime(pubDetail.starts_at) }} ～ {{ pubDetail.ends_at ? formatKbDateTime(pubDetail.ends_at) : '长期' }}</el-descriptions-item>
          <el-descriptions-item label="row_version">{{ pubDetail.row_version }}</el-descriptions-item>
        </el-descriptions>

        <KbErrorAlert v-if="pubActionError && !pubActionType" :error="pubActionError" style="margin-top: 10px" @close="pubActionError = null" />

        <div style="display: flex; flex-wrap: wrap; gap: 8px; margin-top: 14px" data-test="kb-pub-drawer-actions">
          <el-button
            v-if="pubDetail.state === 'active' && session.can(kbPerm(10))"
            type="danger"
            size="small"
            data-test="kb-pub-revoke-btn"
            @click="pubActionError = null; pubActionType = 'revoke'"
          >撤回发布（010）</el-button>
          <el-button
            v-if="pubDetail.state === 'failed' && session.can(kbPerm(33))"
            type="warning"
            size="small"
            data-test="kb-pub-retry-btn"
            @click="pubActionError = null; pubActionType = 'retry'"
          >失败重试（033）</el-button>
          <el-button
            v-if="['revoked', 'expired', 'failed'].includes(String(pubDetail.state))"
            size="small"
            type="primary"
            plain
            data-test="kb-repub-btn"
            @click="republishFromRow(pubDetail)"
          >基于原修订重新发起发布</el-button>
          <span v-if="pubDetail.state === 'pending'" style="font-size: 13px; color: var(--el-text-color-secondary)">当前为 pending 待生效状态，按窗口时间处理。</span>
        </div>
      </template>
    </el-drawer>

    <KbConfirmReasonDialog
      v-model="pubActionDialogOpen"
      :title="pubActionType === 'revoke' ? '撤回发布（010）' : '失败发布重试（033）'"
      :danger="pubActionType === 'revoke'"
      :reason-max="pubActionType === 'revoke' ? 300 : 500"
      :label="pubActionType === 'revoke' ? '撤回原因（1～300 字）' : '重试原因（1～500 字）'"
      :error="pubActionError"
      :loading="pubActionBusy"
      :object-label="pubDetail ? String(pubDetail.target_key) : undefined"
      :impact-note="pubActionType === 'revoke' ? '撤回后该发布立即失效（state=revoked）：公开帮助中心/客户中心/员工检索将不可访问该版本；确认后前端立即清空正文缓存并关闭详情刷新列表。' : '033 将 failed 发布重新置为生效（state=active），并撤回同 target_key 的其他 active 发布。'"
      :confirm-label="pubActionType === 'revoke' ? '确认撤回发布' : '确认重试'"
      @update:model-value="(v: boolean) => { if (!v) pubActionType = null }"
      @clear-error="pubActionError = null"
      @confirm="onPubActionConfirm"
    />

    <KbConfirmReasonDialog
      v-model="reviewDialogOpen"
      :title="reviewActionKey === 'review.pass' ? '复核通过（034）' : reviewActionKey === 'review.revise' ? '要求修订（035）' : '复核下架内容（036）'"
      :need-conclusion="reviewActionKey === 'review.pass'"
      :error="reviewActionError"
      :loading="reviewActionBusy"
      :danger="reviewActionKey === 'review.remove'"
      :object-label="reviewDetail ? `复核单 ${shortId(reviewDetail.id)} / revision ${shortId(reviewDetail.revision_id)}` : undefined"
      :impact-note="reviewActionKey === 'review.pass' ? '034 复核通过仅记录复核结论（不自动解除或变更发布）。需填写 reason 与 conclusion（1～1000 字）。' : reviewActionKey === 'review.revise' ? '035 将复核置为 revise 并向修订作者插入修订待办（desk_todo）；不会立即撤下线上已发布内容。' : '036 将撤回该修订全部 pending/active/failed 发布并触发索引失效！确认后前端立即清空复核正文与跨页缓存视图。'"
      :confirm-label="reviewActionKey === 'review.pass' ? '确认复核通过' : reviewActionKey === 'review.revise' ? '确认要求修订' : '确认下架内容'"
      @update:model-value="(v: boolean) => { if (!v) reviewActionKey = null }"
      @clear-error="reviewActionError = null"
      @confirm="onReviewActionConfirm"
    />
  </div>
</template>
