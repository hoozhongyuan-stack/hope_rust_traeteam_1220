<script setup lang="ts">
// UI-01-02 / REQ-01-1.5：公开产品目录、分类筛选与版本功能对比（价格模式严格脱敏）
import { computed, ref, watch } from 'vue'
import { safeHref, safeImageSrc } from '#shared/utils/html'
import { formatPriceMode } from '#shared/utils/form'
import { str } from '#shared/utils/snapshot'

interface CleanVersion {
  id: string
  name: string
  priceText: string
  priceKind: 'price' | 'consult' | 'none'
  license: string
  features: Record<string, string>
}

interface CleanProduct {
  key: string
  name: string
  category: string
  industry: string
  summary: string
  cover: string
  href: string
  priceKind: 'price' | 'consult' | 'none'
  priceText: string
  license: string
  features: Record<string, string>
  versions: CleanVersion[]
  active: boolean
}

const props = withDefaults(
  defineProps<{
    items: Array<Record<string, unknown>>
    selectedVersionIds?: string[]
  }>(),
  {
    selectedVersionIds: () => [],
  },
)

const emit = defineEmits<{
  (e: 'remove-version', versionId: string): void
  (e: 'clear-selection'): void
}>()

const MAX_COMPARE = 4
const activeCategory = ref('all')
const checkedVersions = ref<string[]>([])
const notice = ref('')
let initializedFromProp = false

watch(
  () => props.selectedVersionIds,
  (ids) => {
    if (!initializedFromProp && ids.length) {
      checkedVersions.value = ids.slice(0, MAX_COMPARE)
      initializedFromProp = true
    }
  },
  { immediate: true },
)

function parseFeatures(raw: unknown): Record<string, string> {
  const out: Record<string, string> = {}
  if (Array.isArray(raw)) {
    for (const item of raw.slice(0, 60)) {
      if (typeof item === 'string' && item.trim()) out[item.trim().slice(0, 60)] = '支持'
      else if (item && typeof item === 'object') {
        const r = item as Record<string, unknown>
        const name = str(r.name, 60) || str(r.label, 60) || str(r.feature, 60) || str(r.key, 60)
        if (!name) continue
        if (/cost|bottom|内部|成本|底价|提成/i.test(name)) continue
        const val = r.supported === false || r.value === false ? '不支持' : str(r.value, 80) || str(r.text, 80) || (r.supported === true ? '支持' : '支持')
        out[name] = val
      }
    }
  } else if (raw && typeof raw === 'object') {
    for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
      if (/cost|bottom|内部|成本|底价|提成/i.test(k)) continue
      const name = k.slice(0, 60)
      out[name] = typeof v === 'boolean' ? (v ? '支持' : '不支持') : str(v, 80) || '支持'
    }
  }
  return out
}

const cleanProducts = computed<CleanProduct[]>(() => {
  const out: CleanProduct[] = []
  props.items.forEach((raw, idx) => {
    if (!raw || typeof raw !== 'object') return
    const status = str(raw.status, 20).toLowerCase()
    const active = raw.active !== false && raw.published !== false && !['archived', 'off_shelf', 'offline', 'disabled', '下架', '停用'].includes(status)
    const name = str(raw.name, 120) || str(raw.title, 120) || `产品 ${idx + 1}`
    const key = str(raw.id, 64) || str(raw.slug, 64) || `p-${idx}-${name}`
    const price = formatPriceMode(raw)
    const features = parseFeatures(raw.features ?? raw.capabilities)
    const versionsRaw = Array.isArray(raw.versions) ? raw.versions : []
    const versions: CleanVersion[] = versionsRaw.slice(0, 20).map((vr, vIdx) => {
      const v = (vr && typeof vr === 'object' ? vr : {}) as Record<string, unknown>
      const vName = str(v.name, 80) || str(v.title, 80) || `版本 ${vIdx + 1}`
      const vp = formatPriceMode({ ...raw, ...v })
      const mergedFeatures = { ...features, ...parseFeatures(v.features) }
      return {
        id: str(v.id, 64) || `${key}-v${vIdx}-${vName}`,
        name: vName,
        priceText: vp.text,
        priceKind: vp.kind,
        license: str(v.license, 60) || str(v.auth_type, 60) || str(raw.license, 60) || str(raw.auth_type, 60),
        features: mergedFeatures,
      }
    })
    out.push({
      key,
      name,
      category: str(raw.category, 60) || str(raw.category_name, 60) || '软件产品',
      industry: str(raw.industry, 60),
      summary: str(raw.summary, 500) || str(raw.description, 500) || str(raw.subtitle, 500),
      cover: safeImageSrc(raw.cover || raw.image || raw.cover_url),
      href: safeHref(raw.href || raw.path || (str(raw.slug) ? `/products/${encodeURIComponent(str(raw.slug))}` : '')),
      priceKind: price.kind,
      priceText: price.text,
      license: str(raw.license, 60) || str(raw.auth_type, 60),
      features,
      versions,
      active,
    })
  })
  return out
})

const activeProducts = computed(() => cleanProducts.value.filter((p) => p.active))

// 下架/失效条目自动从对比勾选移除并提示（UI-01-02）
watch(
  activeProducts,
  (list) => {
    const validIds = new Set<string>()
    for (const p of list) {
      if (p.versions.length) for (const v of p.versions) validIds.add(v.id)
      else validIds.add(`${p.key}::base`)
    }
    const before = checkedVersions.value
    const after = before.filter((id) => validIds.has(id))
    if (after.length !== before.length) {
      checkedVersions.value = after
      notice.value = '部分已下架或失效的产品版本已自动移出对比列表。'
    }
  },
  { immediate: true },
)

const categories = computed(() => {
  const set = new Set<string>()
  for (const p of activeProducts.value) if (p.category) set.add(p.category)
  return [...set]
})

const filteredProducts = computed(() =>
  activeCategory.value === 'all' ? activeProducts.value : activeProducts.value.filter((p) => p.category === activeCategory.value),
)

function toggleVersion(versionKey: string) {
  notice.value = ''
  const idx = checkedVersions.value.indexOf(versionKey)
  if (idx >= 0) {
    checkedVersions.value = checkedVersions.value.filter((x) => x !== versionKey)
    return
  }
  if (checkedVersions.value.length >= MAX_COMPARE) {
    notice.value = `最多同时对比 ${MAX_COMPARE} 个版本，请先移除一个已选版本。`
    return
  }
  checkedVersions.value = [...checkedVersions.value, versionKey]
}

interface CompareRowItem {
  versionId: string
  productName: string
  versionName: string
  priceText: string
  priceKind: 'price' | 'consult' | 'none'
  license: string
  features: Record<string, string>
  consultHref: string
}

const compareItems = computed<CompareRowItem[]>(() => {
  const out: CompareRowItem[] = []
  for (const p of activeProducts.value) {
    if (p.versions.length) {
      for (const v of p.versions) {
        if (checkedVersions.value.includes(v.id)) {
          out.push({
            versionId: v.id,
            productName: p.name,
            versionName: v.name,
            priceText: v.priceText,
            priceKind: v.priceKind,
            license: v.license,
            features: v.features,
            consultHref: `/contact?product=${encodeURIComponent(p.name)}&edition=${encodeURIComponent(v.name)}`,
          })
        }
      }
    } else if (checkedVersions.value.includes(`${p.key}::base`)) {
      out.push({
        versionId: `${p.key}::base`,
        productName: p.name,
        versionName: '标准版本',
        priceText: p.priceText,
        priceKind: p.priceKind,
        license: p.license,
        features: p.features,
        consultHref: `/contact?product=${encodeURIComponent(p.name)}`,
      })
    }
  }
  return out
})

const featureRows = computed(() => {
  const set = new Set<string>()
  for (const item of compareItems.value) for (const k of Object.keys(item.features)) set.add(k)
  return [...set]
})

function clearCompare() {
  checkedVersions.value = []
  notice.value = ''
  emit('clear-selection')
}
</script>

<template>
  <div class="product-library">
    <div class="catalog-layout">
      <aside class="sidebar-panel catalog-aside" aria-label="产品分类">
        <p class="desktop-only-label" style="font-weight: 600; margin: 4px 8px 10px">产品分类</p>
        <div class="category-links">
          <button
            type="button"
            class="cat-btn"
            :class="{ 'is-active': activeCategory === 'all' }"
            :aria-pressed="activeCategory === 'all' ? 'true' : 'false'"
            @click="activeCategory = 'all'"
          >
            全部产品（{{ activeProducts.length }}）
          </button>
          <button
            v-for="c in categories"
            :key="c"
            type="button"
            class="cat-btn"
            :class="{ 'is-active': activeCategory === c }"
            :aria-pressed="activeCategory === c ? 'true' : 'false'"
            @click="activeCategory = c"
          >
            {{ c }}
          </button>
        </div>
      </aside>

      <div>
        <p v-if="notice" class="alert alert-info" role="status" data-testid="compare-notice">{{ notice }}</p>

        <div v-if="filteredProducts.length" class="card-grid" style="grid-template-columns: repeat(auto-fill, minmax(270px, 1fr))">
          <article v-for="p in filteredProducts" :key="p.key" class="card product-card">
            <div class="card-cover">
              <img v-if="p.cover" :src="p.cover" :alt="p.name + ' 产品封面'" loading="lazy" />
              <span v-else>{{ p.name }}</span>
              <span class="cover-badge tag">{{ p.category }}</span>
            </div>
            <h3>{{ p.name }}</h3>
            <p v-if="p.summary" style="line-height: 24px">{{ p.summary }}</p>

            <div style="display: flex; flex-wrap: wrap; gap: 8px; align-items: baseline">
              <span v-if="p.priceKind === 'price'" class="price-text">{{ p.priceText }}</span>
              <a v-else :href="'/contact?product=' + encodeURIComponent(p.name)" class="price-consult">{{ p.priceText }} · 咨询获取方案 ›</a>
            </div>

            <ul v-if="Object.keys(p.features).length" style="list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; font-size: 13px; color: #45536a">
              <li v-for="([fname, val]) in Object.entries(p.features).slice(0, 4)" :key="fname" style="display: flex; justify-content: space-between; gap: 8px">
                <span>{{ fname }}</span>
                <span style="color: #17253d">{{ val }}</span>
              </li>
            </ul>

            <div style="border-top: 1px dashed #dce3ed; padding-top: 10px; display: grid; gap: 8px">
              <span class="req-note">公开版本加入对比：</span>
              <template v-if="p.versions.length">
                <label v-for="v in p.versions" :key="v.id" class="check-label" style="min-height: 36px; justify-content: space-between">
                  <span style="display: inline-flex; align-items: center; gap: 8px">
                    <input type="checkbox" :checked="checkedVersions.includes(v.id)" @change="toggleVersion(v.id)" />
                    <span>{{ v.name }}</span>
                  </span>
                  <span style="color: #52617a; font-size: 13px">{{ v.priceKind === 'price' ? v.priceText : '咨询获取方案' }}</span>
                </label>
              </template>
              <label v-else class="check-label" style="min-height: 36px">
                <input type="checkbox" :checked="checkedVersions.includes(p.key + '::base')" @change="toggleVersion(p.key + '::base')" />
                <span>标准公开版本</span>
              </label>
            </div>

            <div class="card-actions">
              <a v-if="p.href" :href="p.href" class="btn btn-outline btn-sm">产品详情</a>
              <a :href="'/contact?product=' + encodeURIComponent(p.name)" class="btn btn-primary btn-sm">预约演示</a>
            </div>
          </article>
        </div>

        <div v-else class="empty-state" data-testid="product-empty">
          <h3 style="color: #17253d">暂无公开上架的产品</h3>
          <p>本站产品资料正在整理或尚未发布公开版本。您可以先了解企业介绍，或直接咨询获取产品方案。</p>
          <div style="display: flex; justify-content: center; gap: 12px; flex-wrap: wrap; margin-top: 16px">
            <a href="/about" class="btn btn-outline">了解企业介绍</a>
            <a href="/contact" class="btn btn-primary">咨询获取方案</a>
          </div>
        </div>

        <section v-if="compareItems.length" class="compare-panel" aria-labelledby="compare-title" data-testid="compare-panel">
          <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 12px; margin-bottom: 16px">
            <h3 id="compare-title" style="margin: 0">版本功能对比（已选 {{ compareItems.length }} 项）</h3>
            <button type="button" class="btn btn-secondary btn-sm" @click="clearCompare">清空对比</button>
          </div>
          <div class="compare-scroll" tabindex="0" role="region" aria-label="产品版本对比表，可横向滚动">
            <table class="compare-table">
              <thead>
                <tr>
                  <th scope="col">对比项</th>
                  <th v-for="item in compareItems" :key="item.versionId" scope="col">
                    <div style="font-weight: 600">{{ item.productName }}</div>
                    <div style="color: #52617a; font-weight: 400">{{ item.versionName }}</div>
                    <button type="button" class="btn btn-secondary btn-sm" style="margin-top: 8px" @click="toggleVersion(item.versionId)">移除</button>
                  </th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td>公开价格</td>
                  <td v-for="item in compareItems" :key="item.versionId + '-price'">
                    <span v-if="item.priceKind === 'price'" style="font-weight: 600; color: #0c398e">{{ item.priceText }}</span>
                    <a v-else :href="item.consultHref">{{ item.priceText }} · 咨询 ›</a>
                  </td>
                </tr>
                <tr>
                  <td>授权方式</td>
                  <td v-for="item in compareItems" :key="item.versionId + '-license'">{{ item.license || '—（暂无数据）' }}</td>
                </tr>
                <tr v-for="fname in featureRows" :key="'feat-' + fname">
                  <td>{{ fname }}</td>
                  <td v-for="item in compareItems" :key="item.versionId + fname">{{ item.features[fname] || '—（暂无数据）' }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>
      </div>
    </div>
  </div>
</template>

<style scoped>
.category-links {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.cat-btn {
  display: flex;
  align-items: center;
  min-height: 44px;
  padding: 8px 12px;
  border-radius: 6px;
  border: 0;
  background: transparent;
  color: #17253d;
  text-align: left;
  cursor: pointer;
  font-size: 14px;
  white-space: nowrap;
}
.cat-btn.is-active {
  background: #eaf1ff;
  color: #1553c7;
  font-weight: 600;
}
@media (max-width: 991px) {
  .catalog-aside {
    display: flex;
    overflow-x: auto;
    padding: 8px !important;
    gap: 8px;
  }
  .catalog-aside .desktop-only-label {
    display: none;
  }
  .category-links {
    flex-direction: row;
    gap: 8px;
  }
  .cat-btn {
    border: 1px solid #dce3ed;
    border-radius: 999px;
    padding: 0 16px;
  }
}
</style>
