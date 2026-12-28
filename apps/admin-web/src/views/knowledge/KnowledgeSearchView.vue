<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { kbPerm } from '@/lib/knowledgeCatalog'
import {
  charLength,
  formatKbDateTime,
  shortId,
} from '@/lib/knowledgeRules'
import {
  createKbFeedback,
  getKbRecord,
  listKbRecords,
  listMyKbFavorites,
  searchStaffKnowledge,
  setKbFavorite,
  type KbFavoriteItem,
  type KbRow,
} from '@/lib/apiKnowledge'
import { useSessionStore } from '@/stores/session'
import { useKnowledgeStore } from '@/stores/knowledge'
import KbErrorAlert from '@/components/knowledge/KbErrorAlert.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import KbSnippet from '@/components/knowledge/KbSnippet.vue'
import KbAttachmentList from '@/components/knowledge/KbAttachmentList.vue'

const session = useSessionStore()
const knowledgeStore = useKnowledgeStore()

const can073 = computed(() => session.can(kbPerm(73)))
const can069 = computed(() => session.can(kbPerm(69)))
const can057 = computed(() => session.can(kbPerm(57)))
const can051 = computed(() => session.can(kbPerm(51)))

const activeTab = ref('search')

// ---------- 员工检索 018 ----------
const searchForm = reactive({ query: '', environment: '', module: '', product_id: '' })
const searchItems = ref<KbRow[]>([])
const searchLoading = ref(false)
const searchError = ref<unknown>(null)
const searchInputError = ref('')
const searchHasRun = ref(false)
const lastQuery = ref('')
const searchHasMore = ref(false)
const searchNextCursor = ref<string | null>(null)
const searchCursors = ref<Array<string | null>>([null])
const searchCursorIndex = ref(0)
let searchSeq = 0

async function runSearch(resetCursor = true) {
  searchInputError.value = ''
  const q = searchForm.query.trim()
  if (!q) {
    // 空/全空白拦截，不发 018 请求，不当作零命中显示
    searchInputError.value = '请输入关键词（1～120 字）后再检索'
    focusQueryInput()
    return
  }
  if (charLength(q) > 120) {
    searchInputError.value = '关键词不能超过 120 字'
    focusQueryInput()
    return
  }
  if (resetCursor) {
    searchCursors.value = [null]
    searchCursorIndex.value = 0
  }
  const cursor = searchCursors.value[searchCursorIndex.value] ?? null
  const seq = ++searchSeq
  searchLoading.value = true
  searchError.value = null
  try {
    const res = await searchStaffKnowledge({
      query: q,
      environment: searchForm.environment.trim() || null,
      module: searchForm.module.trim() || null,
      product_id: searchForm.product_id.trim() || null,
      limit: 20,
      cursor,
    })
    if (seq !== searchSeq) return
    searchItems.value = res.items
    searchHasMore.value = res.hasMore
    searchNextCursor.value = res.nextCursor
    searchHasRun.value = true
    lastQuery.value = q
  } catch (err) {
    if (seq !== searchSeq) return
    searchError.value = err
  } finally {
    if (seq === searchSeq) searchLoading.value = false
  }
}

function focusQueryInput() {
  requestAnimationFrame(() => {
    const el = document.querySelector('[data-test="kb-search-input"] input') as HTMLInputElement | null
    el?.focus?.()
  })
}

function resetSearchCursorAndRun() {
  searchCursors.value = [null]
  searchCursorIndex.value = 0
  void runSearch(true)
}

function resetSearchFilters() {
  searchForm.environment = ''
  searchForm.module = ''
  searchForm.product_id = ''
  void runSearch(true)
}

function nextSearchPage() {
  if (!searchHasMore.value || !searchNextCursor.value) return
  const nextArr = searchCursors.value.slice(0, searchCursorIndex.value + 1)
  nextArr.push(searchNextCursor.value)
  searchCursors.value = nextArr
  searchCursorIndex.value += 1
  void runSearch(false)
}

function prevSearchPage() {
  if (searchCursorIndex.value <= 0) return
  searchCursorIndex.value -= 1
  void runSearch(false)
}

// ---------- 阅读（019 由 store 管理，先清旧 usage/正文再请求，慢响应丢弃） ----------
const currentReaderRevId = ref<string | null>(null)
const readerAccessNotice = ref('')

async function openRead(revisionId: string, fromFavoriteId?: string) {
  currentReaderRevId.value = revisionId
  readerAccessNotice.value = ''
  feedbackForm.detail = ''
  feedbackForm.helpful = true
  fbSubmittedUsageId.value = null
  fbError.value = null
  links.value = []
  linksError.value = null
  unavailableLinks.value = new Set()

  const ok = await knowledgeStore.loadStaffReader(revisionId)
  if (!ok) {
    const err = knowledgeStore.readerError
    const code = err && typeof err === 'object' && 'code' in err ? String((err as { code?: unknown }).code) : ''
    if (fromFavoriteId && (code === '11_019_KB_UNAVAILABLE' || code === '11_069_ENTRY_HIDDEN' || code === '11_072_VERSION_HIDDEN')) {
      // 来自收藏且正文 0 召回/不可访问：本地移除该项并刷新收藏列表第一页，不删服务端收藏记录
      removeLocalFavorite(fromFavoriteId)
      favNotice.value = '该收藏对应的知识内容已下架、停用或不可访问（019 返回不可访问），已从当前视图移除并刷新收藏列表；服务端收藏记录未自动删除。'
      if (can073.value) void loadFavorites(true)
    }
    return
  }
  const rv = knowledgeStore.readerView
  if (rv?.entryId) {
    await loadEntryVersionForFavorite(rv.entryId)
    if (can051.value) await loadLinks(rv.revisionId)
  }
}

function clearReaderLocal() {
  knowledgeStore.clearReaderView()
  currentReaderRevId.value = null
  readerAccessNotice.value = ''
  fbError.value = null
  links.value = []
}

function onReaderClearContent() {
  clearReaderLocal()
  readerAccessNotice.value = '该资料已不可访问（停用/归档/回收/撤回/下架或权限变化），本地正文、附件与阅读凭证（usage_id）已全部清空。检索列表将按服务端最新结果刷新（0 召回即为空）。'
  void runSearch(false)
  if (can073.value) void loadFavorites(false)
}

// ---------- 收藏 069 / 057 ----------
const entryRvMap = ref<Record<string, number>>({})
const favEntryIds = ref<Set<string>>(new Set())
const favOpError = ref<unknown>(null)

async function loadEntryVersionForFavorite(entryId: string) {
  if (!can057.value) return
  try {
    const res = await getKbRecord('kb-entry', entryId)
    entryRvMap.value = { ...entryRvMap.value, [entryId]: Number(res.data.row_version) }
  } catch {
    // 无权限或不可读时不写入缓存版本，收藏按钮保持禁用
  }
}

const favToggleState = computed(() => {
  const rv = knowledgeStore.readerView
  if (!rv) return { enabled: false, fav: false, label: '收藏', reason: '请先打开正文' }
  if (!rv.entryId) return { enabled: false, fav: false, label: '收藏（缺 entry_id）', reason: '阅读接口（019）未返回 entry_id，无法定位收藏对象，已禁用收藏按钮' }
  if (!can069.value) return { enabled: false, fav: false, label: '收藏', reason: '当前账号无收藏权限（api.11.069）' }
  if (!can057.value) return { enabled: false, fav: false, label: '收藏', reason: '收藏需要以 If-Match 携带条目 row_version，当前账号无 057 条目详情权限，不盲写' }
  const er = entryRvMap.value[rv.entryId]
  if (!er) return { enabled: false, fav: false, label: '收藏', reason: '尚未读取到条目 row_version，请稍候或刷新' }
  const fav = favEntryIds.value.has(rv.entryId)
  return { enabled: true, fav, label: fav ? '取消收藏（069）' : '收藏本条目（069）', reason: '' }
})

async function toggleReaderFavorite() {
  const rv = knowledgeStore.readerView
  if (!rv || !rv.entryId || !favToggleState.value.enabled) return
  const entryId = rv.entryId
  const targetFav = !favToggleState.value.fav
  favOpError.value = null
  try {
    await setKbFavorite(entryId, targetFav, entryRvMap.value[entryId]!)
    const next = new Set(favEntryIds.value)
    if (targetFav) next.add(entryId)
    else next.delete(entryId)
    favEntryIds.value = next
    ElMessage.success(targetFav ? '已加入收藏' : '已取消收藏')
    // 重读 057 保持版本最新，并刷新收藏总数
    await loadEntryVersionForFavorite(entryId)
    if (can073.value) void loadFavorites(true)
  } catch (err) {
    favOpError.value = err
    const code = err && typeof err === 'object' && 'code' in err ? String((err as { code?: unknown }).code) : ''
    if (code === '11_069_ENTRY_HIDDEN') {
      // 条目不可读：本地移除收藏状态并刷新收藏列表，提示非故障
      removeLocalFavorite(entryId)
      favNotice.value = '该条目已不可读或不可收藏（11_069_ENTRY_HIDDEN），收藏状态已按不可见处理并刷新列表。'
      if (can073.value) void loadFavorites(true)
    }
  }
}

// ---------- 我的收藏 073 ----------
const favItems = ref<KbFavoriteItem[]>([])
const favLoading = ref(false)
const favError = ref<unknown>(null)
const favHasMore = ref(false)
const favNextCursor = ref<string | null>(null)
const favTotal = ref<number | null>(null)
const favCursor = ref<string | null>(null)
const favCursorTriedAutoReset = ref(false)
const favNotice = ref('')

const favoritesTabLabel = computed(() => (favTotal.value !== null ? `我的收藏（共 ${favTotal.value} 篇）` : '我的收藏'))

async function loadFavorites(reset = false) {
  if (!can073.value) return
  if (reset) {
    favCursor.value = null
    favCursorTriedAutoReset.value = false
  }
  favLoading.value = true
  favError.value = null
  try {
    const res = await listMyKbFavorites({ limit: 20, cursor: favCursor.value })
    favItems.value = res.items
    favHasMore.value = res.hasMore
    favNextCursor.value = res.nextCursor
    favTotal.value = typeof res.total === 'number' ? res.total : null
    favCursorTriedAutoReset.value = false
    favEntryIds.value = new Set(favItems.value.map((f) => String(f.entry_id)))
  } catch (err) {
    const code = err && typeof err === 'object' && 'code' in err ? String((err as { code?: unknown }).code) : ''
    if (code === '11_073_CURSOR' && !favCursorTriedAutoReset.value) {
      // 游标失效自动重置一次回第一页（只自动一次，避免死循环）
      favCursorTriedAutoReset.value = true
      favCursor.value = null
      favLoading.value = false
      ElMessage.info('收藏分页游标已变化，已自动为您回到第一页')
      return loadFavorites(false)
    }
    favError.value = err
    favItems.value = []
  } finally {
    favLoading.value = false
  }
}

function removeLocalFavorite(key: string) {
  favItems.value = favItems.value.filter((f) => String(f.entry_id) !== key)
  const next = new Set(favEntryIds.value)
  next.delete(key)
  favEntryIds.value = next
}

watch(activeTab, (v) => {
  if (v === 'favorites' && can073.value) void loadFavorites(true)
})

const removingFavId = ref<string | null>(null)
const removeFavError = ref<unknown>(null)

async function unfavoriteItem(item: KbFavoriteItem) {
  if (!can057.value) return
  removingFavId.value = item.entry_id
  removeFavError.value = null
  try {
    const entry = (await getKbRecord('kb-entry', item.entry_id)).data
    await setKbFavorite(item.entry_id, false, Number(entry.row_version))
    removeLocalFavorite(item.entry_id)
    ElMessage.success('已取消收藏（069）')
    await loadFavorites(true)
  } catch (err) {
    const code = err && typeof err === 'object' && 'code' in err ? String((err as { code?: unknown }).code) : ''
    if (code === '11_069_ENTRY_HIDDEN') {
      removeLocalFavorite(item.entry_id)
      favNotice.value = '该条目已不可见（11_069_ENTRY_HIDDEN），已刷新您的收藏列表。'
      await loadFavorites(true)
    } else {
      removeFavError.value = err
    }
  } finally {
    removingFavId.value = null
  }
}

// ---------- 知识互链（051，revision_id 白名单；target_id 经 044 approved 修订再 019 复核） ----------
const links = ref<KbRow[]>([])
const linksLoading = ref(false)
const linksError = ref<unknown>(null)
const unavailableLinks = ref<Set<string>>(new Set())
const linkNotice = ref('')

async function loadLinks(revisionId: string) {
  if (!can051.value) return
  linksLoading.value = true
  linksError.value = null
  linkNotice.value = ''
  try {
    // 注意 051 的筛选白名单键是 revision_id（当前修订 ID），不是 entry_id
    const res = await listKbRecords('kb-link', { revision_id: revisionId }, { limit: 50 })
    links.value = res.items
  } catch (err) {
    links.value = []
    linksError.value = err
  } finally {
    linksLoading.value = false
  }
}

function linkUnavailable(l: KbRow): boolean {
  // 051 契约：target_available=false 或 target_title=null 均为不可见/已下架，绝不回显服务端残留标题
  return l.target_available === false || l.target_title === null || l.target_title === undefined || String(l.target_title).trim() === ''
}

async function openLinkItem(l: KbRow) {
  linkNotice.value = ''
  const linkId = String(l.id)
  if (linkUnavailable(l) || unavailableLinks.value.has(linkId)) return
  if (!session.can(kbPerm(44))) {
    linkNotice.value = '当前账号无修订列表权限（api.11.044），无法解析目标条目的已核准修订，请用上方检索查找相关关键词。'
    return
  }
  const targetEntryId = String(l.target_id || '')
  try {
    const revs = await listKbRecords('kb-revision', { entry_id: targetEntryId, state: 'approved' }, { limit: 50 })
    const sorted = [...revs.items].sort((a, b) => Number(b.revision) - Number(a.revision))
    const targetRev = sorted[0]
    if (!targetRev) {
      unavailableLinks.value = new Set([...unavailableLinks.value, linkId])
      linkNotice.value = '目标条目当前没有已核准（approved）的修订，无法打开阅读。'
      return
    }
    // 通过 019 正式阅读复核目标权限（不可传 entry_id 给 019）
    await openRead(String(targetRev.id))
    if (!knowledgeStore.readerView) {
      unavailableLinks.value = new Set([...unavailableLinks.value, linkId])
      linkNotice.value = '目标修订已通过 019 复核为不可访问（11_019_KB_UNAVAILABLE），已标记不可用并清空旧正文。'
    }
  } catch (err) {
    unavailableLinks.value = new Set([...unavailableLinks.value, linkId])
    const code = err && typeof err === 'object' && 'code' in err ? String((err as { code?: unknown }).code || '') : ''
    const status = err && typeof err === 'object' && 'status' in err ? Number((err as { status?: unknown }).status) : 0
    // 目标在点击瞬间被撤权/下架/隐藏（403/404、*_HIDDEN、11_019_KB_UNAVAILABLE）属正常对象隔离，按不可见占位提示而非系统故障
    if (status === 403 || status === 404 || /_HIDDEN$/.test(code) || code === '11_019_KB_UNAVAILABLE') {
      linkNotice.value = `目标知识已不可见或已下架（${code || `HTTP ${status}`}），已按不可见占位处理，不展示目标标题；非系统故障，其余互链不受影响。`
      linksError.value = null
    } else {
      linkNotice.value = '解析目标修订时发生异常，已临时标记该互链不可点击；可点击「刷新互链」重新读取最新状态。'
      linksError.value = err
    }
  }
}

// ---------- 阅读反馈（020） ----------
const feedbackForm = reactive({ helpful: true, detail: '' })
const fbResultState = ref<{ feedback_id: string; praiseClosed: boolean } | null>(null)
const fbSubmittedUsageId = ref<string | null>(null)
const fbError = ref<unknown>(null)
const fbBusy = ref(false)

async function submitReaderFeedback() {
  const rv = knowledgeStore.readerView
  if (!rv || !rv.usageId || fbBusy.value || !session.can(kbPerm(20))) return
  if (fbSubmittedUsageId.value === rv.usageId) return
  fbBusy.value = true
  fbError.value = null
  try {
    const res = await createKbFeedback({ usage_id: rv.usageId, helpful: feedbackForm.helpful, detail: feedbackForm.detail })
    fbSubmittedUsageId.value = rv.usageId
    fbResultState.value = {
      feedback_id: String(res.data.feedback_id || ''),
      praiseClosed: feedbackForm.helpful && !feedbackForm.detail.trim(),
    }
  } catch (err) {
    // 11_020_USAGE_SCOPE 等失败保留 detail 草稿与 helpful 选择
    fbError.value = err
  } finally {
    fbBusy.value = false
  }
}

async function refreshUsageIdKeepingDraft() {
  if (!currentReaderRevId.value) return
  fbError.value = null
  await knowledgeStore.loadStaffReader(currentReaderRevId.value)
  // usage_id 更新后允许重试；detail 与 helpful 保持用户原输入
  fbSubmittedUsageId.value = null
}

watch(() => knowledgeStore.cacheEpoch, () => {
  // 撤权/停用/归档/回收/撤回/下架信号：检索列表按后端重新拉取（0 召回如实清空），收藏列表同步刷新
  if (searchHasRun.value && lastQuery.value) {
    void runSearch(false)
  }
  if (can073.value && activeTab.value === 'favorites') {
    void loadFavorites(false)
  }
})

onMounted(() => {
  if (can073.value) void loadFavorites(true)
})
</script>

<template>
  <div class="page-container kb-search-page" data-test="kb-search-page">
    <h1 style="margin: 0; font-size: 24px">员工知识检索与阅读</h1>
    <p style="margin: 6px 0 0; color: var(--el-text-color-secondary); font-size: 13px">
      UI-11-08 · API-11-018 检索 · 019 阅读 · 020 反馈 · 073/069 收藏 · 051 互链（服务端逐对象鉴权，不可见内容 0 召回）
    </p>

    <el-tabs v-model="activeTab" style="margin-top: 14px">
      <el-tab-pane label="知识检索" name="search">
        <!-- 搜索栏 -->
        <div style="background: #fff; border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 14px 16px">
          <form data-test="kb-search-form" @submit.prevent="runSearch(true)">
            <div style="display: flex; gap: 8px; flex-wrap: wrap">
              <el-input
                v-model="searchForm.query"
                maxlength="120"
                show-word-limit
                placeholder="输入 1～120 字关键词，如：部署 SLA / 故障排查"
                style="flex: 1; min-width: 260px"
                clearable
                data-test="kb-search-input"
              />
              <el-button type="primary" native-type="submit" :loading="searchLoading" data-test="kb-search-submit">检索（018）</el-button>
            </div>
            <div v-if="searchInputError" style="color: var(--el-color-danger); font-size: 12px; margin-top: 6px" data-test="kb-search-input-error">{{ searchInputError }}</div>
            <div style="display: flex; gap: 8px; flex-wrap: wrap; margin-top: 10px">
              <el-input v-model="searchForm.environment" placeholder="环境筛选（可选，白名单 environment）" size="small" style="width: 230px" />
              <el-input v-model="searchForm.module" placeholder="模块筛选（可选，白名单 module）" size="small" style="width: 230px" />
              <el-input v-model="searchForm.product_id" placeholder="产品 ID product_id（可选 UUID）" size="small" style="width: 280px" />
            </div>
            <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 8px 0 0">
              说明：018 服务端筛选白名单为 query / product_id / release_id / cursor / limit / environment / module，不含 space_id（传 space_id 会返回 422 11_018_FILTER），故本页不向 018 发送 space_id。0 召回仅说明您当前权限与有效发布范围内无匹配内容。
            </p>
          </form>
        </div>

        <KbErrorAlert
          v-if="searchError"
          :error="searchError"
          style="margin-top: 12px"
          @refresh="() => runSearch(false)"
          @retry="() => runSearch(false)"
          @reset-cursor="resetSearchCursorAndRun"
          @reset-filter="resetSearchFilters"
          @close="searchError = null"
        />

        <!-- 搜索结果列表 -->
        <div style="margin-top: 14px" data-test="kb-search-results">
          <div v-if="searchLoading" style="padding: 20px; text-align: center; color: var(--el-text-color-secondary)" data-test="kb-search-loading">正在检索（018）…</div>
          <div v-else-if="!searchHasRun && !searchError" data-test="kb-search-initial" style="padding: 24px; text-align: center; color: var(--el-text-color-secondary); background: #fff; border: 1px dashed var(--el-border-color); border-radius: 8px">
            请输入关键词开始员工知识检索（例如输入产品手册中的术语或故障处理步骤）
          </div>
          <div v-else-if="searchHasRun && !searchItems.length && !searchError" data-test="kb-search-empty" style="padding: 20px; background: #fff; border: 1px solid var(--el-border-color-lighter); border-radius: 8px">
            <EmptyBlock description="在您的可访问范围内无匹配资料（服务端 0 召回）" />
          </div>

          <template v-else>
            <div
              v-for="item in searchItems"
              :key="String(item.revision_id)"
              data-test="kb-search-result-item"
              style="background: #fff; border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 12px 16px; margin-bottom: 10px"
            >
              <div style="display: flex; justify-content: space-between; align-items: flex-start; gap: 8px">
                <h3 style="margin: 0; font-size: 16px">
                  <el-button link type="primary" style="font-size: 16px; font-weight: 700; padding: 0" data-test="kb-result-title-btn" @click="openRead(String(item.revision_id))">{{ item.title }}</el-button>
                </h3>
                <el-tag size="small" type="info">{{ item.space_kind || '知识' }}</el-tag>
              </div>
              <KbSnippet :text="String(item.snippet || '')" :query="lastQuery" />
              <el-button size="small" type="primary" plain data-test="kb-result-open-btn" @click="openRead(String(item.revision_id))">阅读全文（019）</el-button>
            </div>
          </template>

          <div v-if="searchHasRun && (searchItems.length || searchCursorIndex > 0)" style="display: flex; justify-content: space-between; max-width: 260px; margin: 12px 0 0">
            <el-button size="small" :disabled="searchCursorIndex <= 0 || searchLoading" @click="prevSearchPage">上一页</el-button>
            <el-button size="small" :disabled="!searchHasMore || searchLoading" data-test="kb-search-next" @click="nextSearchPage">下一页</el-button>
          </div>
        </div>

        <!-- 撤权/下架清空提示（零旧正文残留） -->
        <el-alert
          v-if="readerAccessNotice && !knowledgeStore.readerView"
          type="info"
          :closable="false"
          style="margin-top: 14px"
          title="阅读内容已清空"
          :description="readerAccessNotice"
          data-test="kb-reader-access-notice"
        />

        <!-- 阅读区 -->
        <div
          v-if="knowledgeStore.readerLoading || knowledgeStore.readerError || knowledgeStore.readerView"
          style="background: #fff; border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 16px 20px; margin-top: 16px"
          data-test="kb-reader-panel"
        >
          <div v-if="knowledgeStore.readerLoading" style="padding: 24px 0; color: var(--el-text-color-secondary)" data-test="kb-reader-loading">
            正在读取最新正文（019）并获取阅读凭证 usage_id（已先清空旧正文与凭证）…
          </div>

          <KbErrorAlert
            v-if="knowledgeStore.readerError"
            :error="knowledgeStore.readerError"
            :show-close="false"
            @clear-content="onReaderClearContent"
            @clear-hidden="clearReaderLocal(); readerAccessNotice = '该版本不可见或已隐藏，本地正文与 usage_id 已清空。'; runSearch(false)"
            @refresh="() => currentReaderRevId && openRead(currentReaderRevId)"
            @retry="() => currentReaderRevId && openRead(currentReaderRevId)"
            @close="clearReaderLocal"
          />

          <template v-if="knowledgeStore.readerView">
            <div style="display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; border-bottom: 1px solid var(--el-border-color-lighter); padding-bottom: 12px">
              <div>
                <h2 style="margin: 0; font-size: 20px" data-test="kb-reader-title">{{ knowledgeStore.readerView.title }}</h2>
                <p style="margin: 6px 0 0; font-size: 12px; color: var(--el-text-color-secondary)">
                  修订 revision_id：<span style="font-family: monospace">{{ knowledgeStore.readerView.revisionId }}</span>
                  <template v-if="knowledgeStore.readerView.revision"> · 版本 V{{ knowledgeStore.readerView.revision }}</template>
                  · usage_id：<span style="font-family: monospace" data-test="kb-reader-usage-id">{{ knowledgeStore.readerView.usageId }}</span>
                </p>
              </div>
              <div style="display: flex; gap: 8px">
                <el-button
                  v-if="session.can(kbPerm(69))"
                  size="small"
                  :type="favToggleState.fav ? 'warning' : 'primary'"
                  :plain="!favToggleState.fav"
                  :disabled="!favToggleState.enabled"
                  data-test="kb-fav-toggle-btn"
                  @click="toggleReaderFavorite"
                >{{ favToggleState.label }}</el-button>
                <el-button size="small" text data-test="kb-reader-close-btn" @click="clearReaderLocal">关闭阅读</el-button>
              </div>
            </div>
            <p v-if="favToggleState.reason" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230); margin: 8px 0 0" data-test="kb-fav-disabled-reason">
              {{ favToggleState.reason }}
            </p>
            <KbErrorAlert v-if="favOpError" :error="favOpError" style="margin-top: 8px" @refresh="() => { if (knowledgeStore.readerView?.entryId) loadEntryVersionForFavorite(knowledgeStore.readerView!.entryId!) }" @close="favOpError = null" />

            <!-- 正文（已 sanitize） -->
            <div class="kb-prose" data-test="kb-reader-body" style="margin-top: 14px; line-height: 1.8; font-size: 15px; word-break: break-word" v-html="knowledgeStore.readerView.safeBody" />

            <!-- 附件 -->
            <div style="margin-top: 16px; border-top: 1px dashed var(--el-border-color); padding-top: 12px">
              <strong style="font-size: 14px">附件列表</strong>
              <KbAttachmentList :attachments="knowledgeStore.readerView.attachments" mode="staff" style="margin-top: 8px" />
            </div>

            <!-- 知识互链（051） -->
            <div style="margin-top: 16px; border-top: 1px dashed var(--el-border-color); padding-top: 12px" data-test="kb-links-section">
              <div style="display: flex; justify-content: space-between; align-items: center">
                <strong style="font-size: 14px">相关知识互链（051）</strong>
                <el-button v-if="can051" size="small" text :loading="linksLoading" @click="loadLinks(knowledgeStore.readerView!.revisionId)">刷新互链</el-button>
              </div>
              <KbErrorAlert v-if="linksError" :error="linksError" style="margin-top: 8px" @close="linksError = null" />
              <p v-if="linkNotice" style="font-size: 12px; color: var(--el-color-warning-dark-2, #b88230)" data-test="kb-link-notice">{{ linkNotice }}</p>
              <p v-if="!can051" style="font-size: 12px; color: var(--el-text-color-secondary)">当前账号无互链列表权限（api.11.051）。</p>
              <p v-else-if="!linksLoading && !links.length && !linksError" style="font-size: 12px; color: var(--el-text-color-secondary)">暂无相关知识链接（源修订不可读或无可见互链时为空，非系统故障）</p>
              <div v-for="l in links" :key="String(l.id)" style="display: flex; justify-content: space-between; align-items: center; padding: 6px 0; border-bottom: 1px solid var(--el-border-color-lighter); font-size: 13px" data-test="kb-link-row">
                <div>
                  <span style="font-weight: 600" data-test="kb-link-title">{{ linkUnavailable(l) ? '目标知识不可见或已下架' : String(l.target_title) }}</span>
                  <span v-if="linkUnavailable(l)" style="margin-left: 8px; font-size: 12px; color: var(--el-text-color-secondary)" data-test="kb-link-placeholder">不可见/已下架占位（不展示标题）</span>
                  <span v-if="l.anchor" style="color: var(--el-text-color-secondary); margin-left: 8px">锚点：{{ l.anchor }}</span>
                </div>
                <el-button
                  v-if="!linkUnavailable(l) && !unavailableLinks.has(String(l.id))"
                  size="small"
                  type="primary"
                  link
                  data-test="kb-link-open"
                  @click="openLinkItem(l)"
                >打开关联知识</el-button>
                <el-button v-else size="small" disabled data-test="kb-link-disabled">{{ linkUnavailable(l) || unavailableLinks.has(String(l.id)) ? '不可见/已下架' : '已停用/不可用' }}</el-button>
              </div>
            </div>

            <!-- 员工阅读反馈（020） -->
            <div style="margin-top: 16px; border-top: 1px solid var(--el-border-color-light); padding-top: 12px" data-test="kb-reader-feedback-section">
              <strong style="font-size: 14px">本文是否有帮助？（020 纠错反馈）</strong>
              <div v-if="fbResultState && fbSubmittedUsageId === knowledgeStore.readerView.usageId" style="margin-top: 8px" data-test="kb-fb-success-card">
                <el-alert
                  type="success"
                  :closable="false"
                  title="感谢您的反馈！同一阅读凭证（usage_id）已提交，避免重复反馈。"
                  :description="`${fbResultState.praiseClosed ? '本次为纯点赞，服务端已按 praise / closed 直接办结，不占用纠错队列。' : '已生成纠错反馈（correction / open），进入维护人处理队列（API-11-011）。'} feedback_id：${fbResultState.feedback_id}`"
                />
              </div>
              <template v-else>
                <div style="margin-top: 8px">
                  <el-radio-group v-model="feedbackForm.helpful" data-test="kb-fb-helpful-radio">
                    <el-radio :value="true">有帮助</el-radio>
                    <el-radio :value="false">没帮助 / 需纠错</el-radio>
                  </el-radio-group>
                </div>
                <el-input
                  v-model="feedbackForm.detail"
                  type="textarea"
                  :rows="3"
                  maxlength="1000"
                  show-word-limit
                  placeholder="补充具体错漏或建议（可留空；点赞留空直接办结，其余进入纠错队列）"
                  style="margin-top: 8px"
                  data-test="kb-fb-detail-input"
                />
                <div style="margin-top: 8px; display: flex; align-items: center; gap: 10px">
                  <el-button
                    type="primary"
                    size="small"
                    :disabled="!session.can(kbPerm(20)) || !knowledgeStore.readerView.usageId"
                    :loading="fbBusy"
                    data-test="kb-fb-submit-btn"
                    @click="submitReaderFeedback"
                  >提交阅读反馈（020）</el-button>
                  <span v-if="!session.can(kbPerm(20))" style="font-size: 12px; color: var(--el-text-color-secondary)">当前账号无 020 权限</span>
                </div>
              </template>
              <KbErrorAlert
                v-if="fbError"
                :error="fbError"
                style="margin-top: 8px"
                @refresh-usage="refreshUsageIdKeepingDraft"
                @close="fbError = null"
              />
            </div>
          </template>
        </div>
      </el-tab-pane>

      <!-- 我的收藏 -->
      <el-tab-pane v-if="can073" :label="favoritesTabLabel" name="favorites">
        <div style="background: #fff; border: 1px solid var(--el-border-color-light); border-radius: 8px; padding: 14px 16px" data-test="kb-favorites-panel">
          <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px; margin-bottom: 10px">
            <strong data-test="kb-fav-total-label">{{ favoritesTabLabel }}</strong>
            <el-button size="small" @click="loadFavorites(true)">刷新收藏</el-button>
          </div>
          <p style="font-size: 12px; color: var(--el-text-color-secondary); margin: 0 0 10px">
            「共 N 篇」为服务端 073 page.total（已过滤当前不可读的收藏），绝不等于未过滤的历史收藏总数。
          </p>
          <el-alert v-if="favNotice" type="info" :closable="true" :title="favNotice" style="margin-bottom: 10px" data-test="kb-fav-notice" @close="favNotice = ''" />
          <KbErrorAlert
            v-if="removeFavError"
            :error="removeFavError"
            @refresh="() => { removeFavError = null; loadFavorites(true) }"
            @close="removeFavError = null"
          />
          <KbErrorAlert
            v-if="favError"
            :error="favError"
            @reset-cursor="() => loadFavorites(true)"
            @refresh="() => loadFavorites(false)"
            @retry="() => loadFavorites(false)"
            @close="favError = null"
          />
          <div v-if="favLoading" style="padding: 16px 0">正在加载我的收藏（073）…</div>
          <div v-else-if="!favItems.length && !favError" data-test="kb-favorites-empty"><EmptyBlock description="当前您没有可查看的收藏条目" /></div>

          <div v-for="f in favItems" :key="String(f.entry_id)" data-test="kb-fav-item" style="display: flex; justify-content: space-between; align-items: center; border: 1px solid var(--el-border-color-lighter); border-radius: 6px; padding: 10px 12px; margin-bottom: 8px">
            <div>
              <div style="font-weight: 600" data-test="kb-fav-title">{{ f.title || '知识资料' }}</div>
              <div style="font-size: 12px; color: var(--el-text-color-secondary); margin-top: 3px">收藏于 {{ formatKbDateTime(f.saved_at) }}（UTC+8）</div>
            </div>
            <div style="display: flex; gap: 8px">
              <el-button size="small" type="primary" plain data-test="kb-fav-open-btn" @click="openRead(String(f.revision_id), String(f.entry_id))">阅读（019）</el-button>
              <el-button
                v-if="can069"
                size="small"
                :disabled="!can057 || removingFavId === f.entry_id"
                :title="!can057 ? '需 057 权限读取条目 row_version 作为 If-Match' : undefined"
                data-test="kb-fav-remove-btn"
                @click="unfavoriteItem(f)"
              >取消收藏</el-button>
            </div>
          </div>

          <div style="display: flex; justify-content: space-between; max-width: 260px; margin-top: 10px">
            <el-button size="small" :disabled="!favCursor || favLoading" @click="favCursor = null; loadFavorites(false)">回第一页</el-button>
            <el-button size="small" :disabled="!favHasMore || !favNextCursor || favLoading" data-test="kb-fav-next" @click="favCursor = favNextCursor; loadFavorites(false)">下一页</el-button>
          </div>
        </div>
      </el-tab-pane>
    </el-tabs>

  </div>
</template>
