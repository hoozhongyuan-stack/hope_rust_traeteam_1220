<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import B3ActionDialog, { type B3ActionPayload } from '@/components/b3/B3ActionDialog.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { useSessionStore } from '@/stores/session'
import { useB3Context } from '@/composables/b3Context'
import { ctApi } from '@/lib/apiB3'
import { asRows, str, type Row } from '@/lib/b2Types'
import {
  DEFERRED_FEATURES,
  buildActionBody,
  buildTemplateBody,
  describeB3Error,
  errText,
  templateActions,
  templateActiveLabel,
  b3Tone,
  type B3ActionOption,
  type TemplateClauseInput,
} from '@/lib/b3Logic'

const session = useSessionStore()
const ctx = useB3Context()

const filters = reactive({ entityId: '', sourceId: '', active: '' })
const items = ref<Row[]>([])
const hasMore = ref(false)
const nextCursor = ref<string | null>(null)
const loading = ref(false)
const loadedOnce = ref(false)
const listError = ref<unknown>(null)
const denied = ref(false)

const detail = ref<Row | null>(null)
const detailError = ref('')
const detailForbidden = ref('')

const createVisible = ref(false)
const formError = ref('')
const saving = ref(false)
const form = reactive({
  entityId: '',
  code: '',
  kind: '软件销售',
  name: '',
  sourceId: '',
  clauses: [{ no: 1, content: '', variablesText: 'seller,buyer' }] as TemplateClauseInput[],
})

const actionDialog = reactive({
  visible: false,
  row: null as Row | null,
  option: null as B3ActionOption | null,
})

const canReadDetail = () => session.can('API-03-047')
const canCreate = () => ctx.canDo('ct.template.create')

function queryOf(cursor?: string | null): Record<string, string | number> {
  const q: Record<string, string | number> = { limit: 20 }
  if (filters.entityId.trim()) q.entity_id = filters.entityId.trim()
  if (filters.sourceId.trim()) q.source_id = filters.sourceId.trim()
  if (filters.active) q.active = filters.active
  if (cursor) q.cursor = cursor
  return q
}

async function load(reset = true) {
  if (!session.can('API-03-035')) {
    denied.value = true
    items.value = []
    return
  }
  denied.value = false
  loading.value = true
  listError.value = null
  try {
    const res = await ctApi.listTemplates(queryOf(reset ? null : nextCursor.value))
    items.value = reset ? res.items : [...items.value, ...res.items]
    hasMore.value = res.hasMore
    nextCursor.value = res.nextCursor
    loadedOnce.value = true
  } catch (err) {
    listError.value = err
    if (reset) items.value = []
  } finally {
    loading.value = false
  }
}

async function loadMore() {
  if (!hasMore.value || loading.value) return
  await load(false)
}

function resetFilters() {
  filters.entityId = ''
  filters.sourceId = ''
  filters.active = ''
  void load(true)
}

async function openDetail(id: string) {
  detailError.value = ''
  detailForbidden.value = ''
  if (!canReadDetail()) {
    detail.value = null
    detailForbidden.value = '当前账号缺少 API-03-047（模板详情读取），不发起详情请求。'
    return
  }
  try {
    detail.value = await ctApi.getTemplate(id)
  } catch (err) {
    detail.value = null
    detailError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  }
}

function closeDetail() {
  detail.value = null
  detailError.value = ''
  detailForbidden.value = ''
}

function openCreate() {
  if (!canCreate()) {
    ElMessage.warning('当前账号缺少 API-03-001（登记合同模板）权限点。')
    return
  }
  formError.value = ''
  form.entityId = ''
  form.code = ''
  form.kind = '软件销售'
  form.name = ''
  form.sourceId = ''
  form.clauses = [{ no: 1, content: '', variablesText: 'seller,buyer' }]
  createVisible.value = true
}

function addClause() {
  const nextNo = form.clauses.reduce((m, c) => Math.max(m, Number(c.no) || 0), 0) + 1
  form.clauses.push({ no: nextNo, content: '', variablesText: '' })
}

function removeClause(idx: number) {
  if (form.clauses.length <= 1) return
  form.clauses.splice(idx, 1)
}

async function submitCreate() {
  formError.value = ''
  const built = buildTemplateBody({
    entityId: form.entityId,
    code: form.code,
    kind: form.kind,
    name: form.name,
    sourceId: form.sourceId,
    clauses: form.clauses,
  })
  if (!built.ok) {
    formError.value = built.error || '表单校验未通过'
    return
  }
  saving.value = true
  try {
    await ctx.runWrite({
      ruleId: 'ct.template.create',
      resource: 'ct-template',
      id: '',
      row: { row_version: 1 },
      send: () => ctApi.createTemplate(built.body),
      successText: '合同模板已登记（初始停用，启用后方可被新合同引用）',
      throwOnError: true,
    })
    createVisible.value = false
    await load(true)
  } catch (err) {
    formError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    saving.value = false
  }
}

function openAction(row: Row, option: B3ActionOption) {
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  actionDialog.row = row
  actionDialog.option = option
  actionDialog.visible = true
}

async function submitAction(payload: B3ActionPayload) {
  const row = actionDialog.row
  const option = actionDialog.option
  if (!row || !option) return
  const built = buildActionBody({
    reason: payload.reason,
    evidenceText: payload.evidence_ids.join(','),
    approvalId: payload.approval_id || '',
    until: payload.until || '',
    conclusion: payload.conclusion || '',
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(row, 'id')
  const done = await ctx.runWrite({
    ruleId: option.ruleId,
    resource: 'ct-template',
    id,
    row,
    localBody: { active: row.active },
    send: (version) => ctApi.transition('ct-template', id, option.act, built.body, version),
    successText: `${option.label}成功（SM0301-1 ${option.act}）`,
    throwOnError: true,
    onSuccess: async () => {
      await load(true)
      if (detail.value && str(detail.value, 'id') === id) await openDetail(id)
    },
  })
  if (done === undefined) throw new Error('__B3_VERSION_HANDLED__')
}

onMounted(() => {
  void load(true)
})
</script>

<template>
  <div class="b3-page">
    <PageHeader
      title="合同模板库"
      ui-code="UI-03-01"
      description="模板分类、模板版本与条款预览；SM0301-1 启用/停用"
      extra-meta="REQ-03-1.2 / API-03-001/013/014/035/047"
    >
      <template #actions>
        <el-button type="primary" data-test="tpl-create" :disabled="!canCreate()" @click="openCreate">登记合同模板</el-button>
      </template>
    </PageHeader>

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="tpl-denied" title="当前账号无合同模板库访问权限（API-03-035），未发起任何业务请求。" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="b3-filters">
        <el-input v-model="filters.entityId" placeholder="签约主体 entity_id" class="mono" data-test="tpl-filter-entity" style="width: 260px" />
        <el-input v-model="filters.sourceId" placeholder="模板底稿 source_id" class="mono" data-test="tpl-filter-source" style="width: 260px" />
        <el-select v-model="filters.active" placeholder="启停状态" clearable data-test="tpl-filter-active" style="width: 140px">
          <el-option label="启用" value="true" />
          <el-option label="停用" value="false" />
        </el-select>
        <el-button type="primary" data-test="tpl-search" @click="load(true)">查询</el-button>
        <el-button data-test="tpl-reset" @click="resetFilters">重置筛选</el-button>
      </div>
    </el-card>

    <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

    <el-alert v-if="listError" type="error" :closable="false" show-icon :title="errText(listError)" style="margin-bottom: 12px" data-test="tpl-list-error" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <el-table v-loading="loading" :data="items" size="small" border data-test="tpl-table">
        <el-table-column label="模板编号" min-width="160">
          <template #default="{ row }">
            <span class="mono" data-test="tpl-code">{{ row.code }}</span>
          </template>
        </el-table-column>
        <el-table-column label="修订" width="80">
          <template #default="{ row }"><span data-test="tpl-revision">{{ row.revision }}</span></template>
        </el-table-column>
        <el-table-column prop="kind" label="合同类型" min-width="110" />
        <el-table-column label="状态" width="100">
          <template #default="{ row }">
            <el-tag size="small" :type="b3Tone(row.active ? 'active' : 'draft')" data-test="tpl-active">{{ templateActiveLabel(row.active) }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="主体" min-width="150">
          <template #default="{ row }"><span class="mono">{{ String(row.entity_id || '').slice(0, 8) }}…</span></template>
        </el-table-column>
        <el-table-column prop="updated_at" label="更新时间" min-width="170" />
        <el-table-column label="操作" width="280" fixed="right">
          <template #default="{ row }">
            <div class="actions-row">
              <el-button
                v-if="canReadDetail()"
                size="small"
                link
                type="primary"
                :data-test="`tpl-detail-${row.id}`"
                @click="openDetail(row.id)"
              >
                查看详情
              </el-button>
              <template v-for="opt in templateActions(row)" :key="opt.act">
                <el-button
                  v-if="ctx.canDo(opt.ruleId)"
                  size="small"
                  :type="opt.danger ? 'danger' : 'primary'"
                  plain
                  :disabled="Boolean(opt.disabledReason)"
                  :data-test="`tpl-action-${opt.act}`"
                  @click="openAction(row, opt)"
                >
                  {{ opt.label }}
                </el-button>
              </template>
            </div>
            <div v-for="opt in templateActions(row)" :key="`reason-${opt.act}`">
              <span v-if="opt.disabledReason" class="b3-inline-reason">{{ opt.disabledReason }}</span>
            </div>
          </template>
        </el-table-column>
      </el-table>

      <EmptyBlock
        v-if="loadedOnce && !items.length && !loading"
        :filter-empty="Boolean(filters.entityId || filters.sourceId || filters.active)"
        description="暂无合同模板"
        :can-create="canCreate()"
        create-label="登记合同模板"
        @clear="resetFilters"
        @create="openCreate"
      />

      <div v-if="hasMore" style="margin-top: 10px; text-align: center">
        <el-button :loading="loading" data-test="tpl-load-more" @click="loadMore">加载更多</el-button>
      </div>
    </el-card>

    <el-card v-if="detail || detailError || detailForbidden" shadow="never" data-test="tpl-detail-card">
      <template #header>
        <div class="actions-row" style="justify-content: space-between">
          <strong>模板详情（API-03-047）</strong>
          <el-button size="small" text @click="closeDetail">关闭详情</el-button>
        </div>
      </template>
      <el-alert v-if="detailError" type="error" :closable="false" show-icon :title="detailError" data-test="tpl-detail-error" />
      <el-alert v-else-if="detailForbidden" type="warning" :closable="false" show-icon :title="detailForbidden" data-test="tpl-detail-forbidden" />
      <template v-else-if="detail">
        <el-descriptions :column="3" size="small" border>
          <el-descriptions-item label="模板编号"><span class="mono" data-test="tpl-detail-code">{{ detail.code }}</span></el-descriptions-item>
          <el-descriptions-item label="修订">{{ detail.revision }}</el-descriptions-item>
          <el-descriptions-item label="合同类型">{{ detail.kind }}</el-descriptions-item>
          <el-descriptions-item label="名称" :span="2">{{ detail.name }}</el-descriptions-item>
          <el-descriptions-item label="状态">{{ templateActiveLabel(detail.active) }}</el-descriptions-item>
          <el-descriptions-item label="签约主体"><span class="mono">{{ detail.entity_id }}</span></el-descriptions-item>
          <el-descriptions-item label="模板文件 source_id"><span class="mono">{{ detail.source_id }}</span></el-descriptions-item>
          <el-descriptions-item label="更新时间">{{ detail.updated_at }}</el-descriptions-item>
          <el-descriptions-item label="创建时间" :span="3">{{ detail.created_at }}</el-descriptions-item>
        </el-descriptions>

        <h3 class="b3-h3">条款预览（clauses）</h3>
        <el-table :data="asRows(detail.clauses)" size="small" border data-test="tpl-clauses">
          <el-table-column prop="no" label="条款号" width="80" />
          <el-table-column prop="content" label="条款内容" min-width="320" />
          <el-table-column label="变量" min-width="180">
            <template #default="{ row }">
              <span class="mono">{{ Array.isArray(row.variables) ? row.variables.join(', ') : '—' }}</span>
            </template>
          </el-table-column>
        </el-table>
        <p class="muted" style="font-size: 12px; margin-top: 8px">
          变量仅允许：{{ ['seller', 'buyer', 'title', 'fixed_amount', 'signers', 'service_start', 'payment_terms', 'delivery_scope'].join(' / ') }}；缺失/无效变量登记返回 422 03_001_TEMPLATE。
        </p>
      </template>
    </el-card>

    <el-card shadow="never" style="margin-top: 12px">
      <template #header><strong>顺延与禁用能力说明（不冒充已实现）</strong></template>
      <div class="b3-deferred-list">
        <div v-for="f in DEFERRED_FEATURES" :key="f.key" class="b3-deferred-item">
          <el-button size="small" disabled :data-test="`tpl-deferred-${f.key}`">{{ f.label }}（未开放）</el-button>
          <span class="muted">{{ f.reason }}</span>
        </div>
      </div>
    </el-card>

    <el-dialog v-model="createVisible" title="登记合同模板（API-03-001）" width="720px" style="max-width: calc(100vw - 32px)">
      <el-alert v-if="formError" type="error" :closable="false" show-icon :title="formError" style="margin-bottom: 12px" data-test="tpl-form-error" />
      <el-form label-position="top">
        <div class="b3-grid-2">
          <el-form-item label="签约主体 entity_id（必填，UUID）" required>
            <el-input v-model="form.entityId" class="mono" data-test="tpl-entity" placeholder="所属签约主体 UUID" />
          </el-form-item>
          <el-form-item label="模板文件 source_id（必填，sys_file ready UUID）" required>
            <el-input v-model="form.sourceId" class="mono" data-test="tpl-source" placeholder="模板底稿文件 UUID" />
          </el-form-item>
          <el-form-item label="模板号 code（≤48）" required>
            <el-input v-model="form.code" data-test="tpl-code-input" maxlength="48" />
          </el-form-item>
          <el-form-item label="合同类型 kind（≤24）" required>
            <el-input v-model="form.kind" data-test="tpl-kind" maxlength="24" />
          </el-form-item>
        </div>
        <el-form-item label="名称 name（≤120）" required>
          <el-input v-model="form.name" data-test="tpl-name" maxlength="120" />
        </el-form-item>
        <h3 class="b3-h3">条款 clauses（至少 1 条）</h3>
        <div v-for="(c, idx) in form.clauses" :key="idx" class="b3-clause-row">
          <el-input v-model.number="c.no" type="number" :data-test="`tpl-clause-no-${idx}`" style="width: 90px" placeholder="条款号" />
          <el-input v-model="c.content" type="textarea" :rows="2" :data-test="`tpl-clause-content-${idx}`" placeholder="条款内容（≤8000 字）" style="flex: 1" />
          <el-input v-model="c.variablesText" :data-test="`tpl-clause-vars-${idx}`" placeholder="变量（逗号分隔，如 seller,buyer）" style="width: 220px" />
          <el-button size="small" :disabled="form.clauses.length <= 1" :data-test="`tpl-clause-remove-${idx}`" @click="removeClause(idx)">删除</el-button>
        </div>
        <el-button size="small" plain data-test="tpl-add-clause" @click="addClause">新增条款</el-button>
        <p class="muted" style="font-size: 12px; margin-top: 8px">
          模板登记后初始为停用（active=false），需由配置管理员（API-03-013）启用；模板文件未就绪时服务端返回 422 03_001_TEMPLATE（TBD-42）。
        </p>
      </el-form>
      <template #footer>
        <el-button :disabled="saving" @click="createVisible = false">取消编辑</el-button>
        <el-button type="primary" :loading="saving" data-test="tpl-submit" @click="submitCreate">登记模板</el-button>
      </template>
    </el-dialog>

    <B3ActionDialog
      v-if="actionDialog.option"
      v-model="actionDialog.visible"
      :title="`${actionDialog.option.label}合同模板`"
      :action-label="actionDialog.option.label"
      :target-summary="actionDialog.row ? `模板 ${actionDialog.row.code} · 修订 ${actionDialog.row.revision} · 当前${templateActiveLabel(actionDialog.row.active)}` : ''"
      :impact-text="actionDialog.option.act === 'sm0301-1-a02' ? '停用后禁止新引用，已签合同引用保留；依赖失效停止选用（SM0301-1-A02）。' : '启用后开放新业务引用并刷新可用模板（SM0301-1-A01）。'"
      :danger="actionDialog.option.danger"
      :reason-default="actionDialog.option.reasonDefault"
      :needs-evidence="Boolean(actionDialog.option.needsEvidence)"
      :evidence-hint="actionDialog.option.evidenceHint || ''"
      :needs-approval="actionDialog.option.needsApproval || 'none'"
      :approval-hint="actionDialog.option.approvalHint || ''"
      :submit="submitAction"
    />
  </div>
</template>
