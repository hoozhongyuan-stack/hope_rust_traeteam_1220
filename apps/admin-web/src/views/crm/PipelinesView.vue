<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { STANDARD_STAGE_REFERENCE } from '@/lib/b2Catalog'
import { pipelineTransitionActions, validateStageProbability, parseJsonObjectText } from '@/lib/b2Logic'
import { ratioToPercentText } from '@/lib/decimal'
import { str, type Row } from '@/lib/b2Types'

const router = useRouter()
const ctx = provideB2Context()
const pipelines = ref<Row[]>([])
const stages = ref<Row[]>([])
const opportunities = ref<Row[]>([])
const loading = ref(true)
const selectedPipeline = ref('')

const selectedPipelineRow = computed(() => pipelines.value.find((p) => str(p, 'id') === selectedPipeline.value) || null)
const currentStages = computed(() =>
  stages.value
    .filter((s) => !selectedPipeline.value || str(s, 'pipeline_id') === selectedPipeline.value)
    .sort((a, b) => Number(a.sort || 0) - Number(b.sort || 0)),
)

async function loadAll() {
  loading.value = true
  await Promise.all([
    ctx.guardedLoad('crm-pipeline', () => listRecords('crm-pipeline'), (r) => (pipelines.value = r)),
    ctx.guardedLoad('crm-stage', () => listRecords('crm-stage'), (r) => (stages.value = r)),
    ctx.guardedLoad('crm-opportunity', () => listRecords('crm-opportunity'), (r) => (opportunities.value = r)),
  ])
  if (!selectedPipeline.value && pipelines.value.length) selectedPipeline.value = str(pipelines.value[0], 'id')
  loading.value = false
}
onMounted(loadAll)

// ---------------- 流程新建与启停 ----------------
const pipeOpen = ref(false)
const pipeSaving = ref(false)
const pipeError = ref('')
const pipeForm = reactive({ code: '', name: '', criteriaText: '{}' })

function openPipeCreate() {
  Object.assign(pipeForm, {
    code: `PIPE_${Date.now().toString(36).toUpperCase().slice(-6)}`,
    name: '',
    criteriaText: '{}',
  })
  pipeError.value = ''
  pipeOpen.value = true
}

async function submitPipeCreate() {
  pipeError.value = ''
  const cr = parseJsonObjectText(pipeForm.criteriaText, 'criteria 适用条件')
  if (!cr.ok) {
    pipeError.value = cr.error || 'criteria 非法'
    return
  }
  if (!pipeForm.code.trim() || pipeForm.code.trim().length > 48 || !pipeForm.name.trim() || pipeForm.name.trim().length > 100) {
    pipeError.value = '流程编码 code（≤48）与名称 name（≤100）必填'
    return
  }
  pipeSaving.value = true
  try {
    await ctx.runAction('pipeline.create', () =>
      crmB2Api.createPipeline({ code: pipeForm.code.trim(), name: pipeForm.name.trim(), criteria: cr.value }), {
        throwOnError: true,
        onSuccess: async (res) => {
          pipeOpen.value = false
          ElMessage.success('销售流程已创建（初态停用 enabled=false；请添加阶段后启用流程）')
          await loadAll()
          const nid = str(res, 'id')
          if (nid) selectedPipeline.value = nid
        },
      })
  } catch (err) {
    pipeError.value = err instanceof Error ? err.message : String(err)
  } finally {
    pipeSaving.value = false
  }
}

const pipeActOpen = ref(false)
const pipeActOpt = ref<{ act: string; ruleId: string; label: string; reasonDefault: string } | null>(null)
const pipeActReason = ref('')

function startPipeAction(opt: { act: string; ruleId: string; label: string; reasonDefault: string }) {
  pipeActOpt.value = opt
  pipeActReason.value = opt.reasonDefault
  pipeActOpen.value = true
}

async function submitPipeAction() {
  if (!selectedPipelineRow.value || !pipeActOpt.value || !pipeActReason.value.trim()) return
  const row = selectedPipelineRow.value
  const opt = pipeActOpt.value
  await ctx.runTransition(opt.ruleId, {
  resource: 'crm-pipeline',
  id: str(row, 'id'),
  row: row,
  send: (v: number) => crmB2Api.pipelineAction(str(row, 'id'), opt.act, pipeActReason.value.trim(), v),
  onSuccess: async () => {
      pipeActOpen.value = false
      await loadAll()
    },
})
}

// ---------------- 阶段新建（API-02-029） ----------------
const stageOpen = ref(false)
const stageSaving = ref(false)
const stageError = ref('')
const stageForm = reactive({ pipeline_id: '', name: '', sort: 10, probability: '0.2', outcome: 'open', skip_allowed: false, requiredDataText: '{}' })

function openStageCreate(prefill?: { name: string; sort: number; probability: string; outcome: string }) {
  Object.assign(stageForm, {
    pipeline_id: selectedPipeline.value || str(pipelines.value[0], 'id'),
    name: prefill?.name || '',
    sort: prefill?.sort ?? (currentStages.value.length + 1) * 10,
    probability: prefill?.probability || '0.2',
    outcome: prefill?.outcome || 'open',
    skip_allowed: false,
    requiredDataText: '{}',
  })
  stageError.value = ''
  stageOpen.value = true
}

async function submitStageCreate() {
  stageError.value = ''
  if (!stageForm.pipeline_id) {
    stageError.value = '请选择所属流程 pipeline_id'
    return
  }
  if (!stageForm.name.trim() || stageForm.name.trim().length > 80) {
    stageError.value = '阶段名称 name 必填且不超过 80 字'
    return
  }
  if (!Number.isInteger(Number(stageForm.sort))) {
    stageError.value = '阶段顺序 sort 必须为整数'
    return
  }
  const prob = validateStageProbability(stageForm.probability, stageForm.outcome)
  if (!prob.ok) {
    stageError.value = prob.error || '概率非法'
    return
  }
  const rd = parseJsonObjectText(stageForm.requiredDataText, 'required_data 必做资料')
  if (!rd.ok) {
    stageError.value = rd.error || 'required_data 非法'
    return
  }
  stageSaving.value = true
  try {
    await ctx.runAction('stage.create', () =>
      crmB2Api.createStage({
        pipeline_id: stageForm.pipeline_id,
        name: stageForm.name.trim(),
        sort: Number(stageForm.sort),
        probability: prob.value,
        required_data: rd.value,
        skip_allowed: Boolean(stageForm.skip_allowed),
        outcome: stageForm.outcome,
      }), {
        throwOnError: true,
        onSuccess: async () => {
          stageOpen.value = false
          selectedPipeline.value = stageForm.pipeline_id
          ElMessage.success('销售阶段已创建（同流程 sort 与 name 唯一，概率按十进制字符串落库）')
          await loadAll()
        },
      })
  } catch (err) {
    stageError.value = err instanceof Error ? err.message : String(err)
  } finally {
    stageSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="销售流程配置" ui-code="UI-02-09" description="流程新建/启停与阶段新建已放开（配置写限 all_authorized 主管/管理员）；已建商机固定原流程，停用流程不影响存量" >
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 销售流程配置</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button size="small" plain @click="router.push('/crm/opportunities')">前往商机看板</el-button>
        <ActionButton rule-id="pipeline.create" label="新建流程版本" type="primary" test-id="create-pipeline-btn" @click="openPipeCreate" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09']" />

    <div class="pipeline-layout">
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">
          <span>流程版本（共享读已开放）</span>
          <ActionButton rule-id="pipeline.create" label="新建" size="small" link test-id="create-pipeline-inline-btn" @click="openPipeCreate" />
        </div>
        <div class="pipe-list" data-test="pipeline-list">
          <div v-for="p in pipelines" :key="str(p, 'id')" :class="['pipe-item', { active: selectedPipeline === str(p, 'id') }]" @click="selectedPipeline = str(p, 'id')">
            <button type="button" style="all: unset; cursor: pointer; display: block; width: 100%" :data-test="`select-pipeline-${p.id}`">
              <div><strong>{{ p.name }}</strong> <el-tag size="small" effect="plain">V{{ p.revision }}</el-tag></div>
              <div class="mono muted" style="font-size: 11px">{{ p.code }}</div>
            </button>
            <div class="actions-row" style="margin-top: 4px; justify-content: space-between">
              <StatusPill :value="p.enabled ? 'active' : 'disabled'" :label="p.enabled ? '启用' : '停用'" />
            </div>
          </div>
        </div>
        <EmptyBlock v-if="!pipelines.length && !loading" description="暂无流程数据（主管/管理员可点击「新建流程版本」创建）" />
      </div>

      <div class="panel">
        <div class="panel-title">
          <span>阶段栏与节点约束 · {{ selectedPipelineRow?.name || '全部流程阶段' }}</span>
          <div class="actions-row" v-if="selectedPipelineRow">
            <template v-for="opt in pipelineTransitionActions(selectedPipelineRow)" :key="opt.act">
              <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" plain :danger="Boolean(selectedPipelineRow.enabled)" :test-id="`pipeline-act-${opt.act}`" @click="startPipeAction(opt)" />
            </template>
            <ActionButton rule-id="stage.create" label="新建阶段" size="small" type="primary" test-id="create-stage-btn" @click="openStageCreate()" />
          </div>
          <ActionButton v-else rule-id="stage.create" label="新建阶段" size="small" type="primary" test-id="create-stage-btn-empty" @click="openStageCreate()" />
        </div>
        <div v-if="currentStages.length" class="stage-lanes" data-test="stage-lanes">
          <div v-for="s in currentStages" :key="str(s, 'id')" class="stage-card" :class="{ terminal: s.outcome !== 'open' }">
            <div class="stage-sort">sort={{ s.sort }} · {{ s.outcome === 'open' ? '中间阶段' : s.outcome === 'won' ? '成交结局' : '输单结局' }}</div>
            <h3 style="margin: 6px 0">{{ s.name }}</h3>
            <div style="font-size: 18px; font-weight: 700; color: #1553C7">{{ ratioToPercentText(s.probability) }}</div>
            <div class="muted" style="font-size: 12px; margin-top: 4px">跳过失序：{{ s.skip_allowed ? '允许跳过' : '不允许跳过（需校验跳阶条件）' }}</div>
            <div class="muted" style="font-size: 11px; margin-top: 4px">必做资料 required_data：{{ JSON.stringify(s.required_data || {}) }}</div>
          </div>
        </div>
        <EmptyBlock v-else description="所选流程暂无阶段记录（请点击「新建阶段」添加；启用流程要求至少一个阶段）" />

        <el-alert type="info" :closable="false" show-icon title="流程切换与存量约束" description="停用流程只阻止新商机选用，不迁移存量商机 stage_id；切换存量商机流程的映射接口未定义，本页不提供假切换按钮。" style="margin: 14px 0" />

        <el-divider content-position="left">正式需求 §2.12 标准软件销售默认阶段参考（点击「套用」可填入新建阶段表单）</el-divider>
        <el-table :data="STANDARD_STAGE_REFERENCE" size="small" border>
          <el-table-column prop="sort" label="顺序" width="70" />
          <el-table-column prop="name" label="阶段名称" min-width="220" />
          <el-table-column label="成交概率" width="110"><template #default="{ row }">{{ ratioToPercentText(row.probability) }}</template></el-table-column>
          <el-table-column label="结局分类" width="110"><template #default="{ row }"><el-tag size="small" :type="row.outcome === 'open' ? 'primary' : 'warning'">{{ row.outcome }}</el-tag></template></el-table-column>
          <el-table-column label="触发规则说明" min-width="220">
            <template #default="{ row }">{{ row.outcome === 'won' ? '仅首份正式销售合同生效系统触发 A04/A05，禁手工赢单' : row.outcome === 'lost' ? '输单必填输单原因（服务端 lost 重激活 a03 未实现）' : '正常推进中间阶段' }}</template>
          </el-table-column>
          <el-table-column label="操作" width="100">
            <template #default="{ row }">
              <ActionButton rule-id="stage.create" label="套用新建" link size="small" :test-id="`use-ref-stage-${row.sort}`" @click="openStageCreate({ name: row.name, sort: row.sort, probability: row.probability, outcome: row.outcome })" />
            </template>
          </el-table-column>
        </el-table>
      </div>
    </div>

    <div class="muted" style="font-size: 12px">当前可见商机数（用于核对流程关联）：{{ opportunities.length }} · 概率接口按 1=100% 十进制字符串存储（0.6 = 60%），前端使用字符串十进制规范化不经过浮点乘法。</div>

    <!-- 新建流程弹窗 -->
    <el-dialog v-model="pipeOpen" title="新建销售流程版本（API-02-028）" width="540px" data-test="pipeline-create-dialog">
      <div v-if="pipeError" class="field-error-msg" role="alert" data-test="pipeline-create-error">{{ pipeError }}</div>
      <el-form label-position="top" @submit.prevent="submitPipeCreate">
        <el-form-item label="流程编码 code（≤48，同 code 自动递增 revision）" required><el-input v-model="pipeForm.code" maxlength="48" class="mono" data-test="pipeline-code-input" /></el-form-item>
        <el-form-item label="流程名称 name（≤100）" required><el-input v-model="pipeForm.name" maxlength="100" data-test="pipeline-name-input" /></el-form-item>
        <el-form-item label="适用条件 criteria（JSON 对象）"><el-input v-model="pipeForm.criteriaText" type="textarea" :rows="2" class="mono" data-test="pipeline-criteria-input" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="pipeOpen = false">取消</el-button>
        <ActionButton rule-id="pipeline.create" label="创建流程版本" :loading="pipeSaving" test-id="submit-pipeline-create" @click="submitPipeCreate" />
      </template>
    </el-dialog>

    <!-- 新建阶段弹窗 -->
    <el-dialog v-model="stageOpen" title="新建销售阶段（API-02-029）" width="580px" data-test="stage-create-dialog">
      <div v-if="stageError" class="field-error-msg" role="alert" data-test="stage-create-error">{{ stageError }}</div>
      <el-form label-position="top" @submit.prevent="submitStageCreate">
        <el-form-item label="所属流程 pipeline_id" required>
          <el-select v-model="stageForm.pipeline_id" style="width: 100%" data-test="stage-pipeline-select">
            <el-option v-for="p in pipelines" :key="str(p, 'id')" :value="str(p, 'id')" :label="`${str(p, 'name')}（${str(p, 'code')} V${p.revision}）`" />
          </el-select>
        </el-form-item>
        <div style="display: grid; grid-template-columns: 1.6fr 1fr 1.2fr; gap: 10px">
          <el-form-item label="阶段名称 name" required><el-input v-model="stageForm.name" maxlength="80" data-test="stage-name-input" /></el-form-item>
          <el-form-item label="顺序 sort（同流程唯一）" required><el-input-number v-model="stageForm.sort" style="width: 100%" data-test="stage-sort-input" /></el-form-item>
          <el-form-item label="结局 outcome">
            <el-select v-model="stageForm.outcome" style="width: 100%" data-test="stage-outcome-select">
              <el-option label="open 中间阶段" value="open" />
              <el-option label="won 成交结局（概率须 1）" value="won" />
              <el-option label="lost 输单结局（概率须 0）" value="lost" />
            </el-select>
          </el-form-item>
        </div>
        <div style="display: grid; grid-template-columns: 1fr 1.4fr; gap: 12px; align-items: end">
          <el-form-item label="成交概率 probability（0~1 十进制字符串）" required><el-input v-model="stageForm.probability" class="mono" placeholder="如 0.35" data-test="stage-probability-input" /></el-form-item>
          <el-form-item label="允许跳阶 skip_allowed"><el-switch v-model="stageForm.skip_allowed" data-test="stage-skip-switch" /></el-form-item>
        </div>
        <el-form-item label="必做资料 required_data（JSON 对象，如 {&quot;evidence&quot;:1}）"><el-input v-model="stageForm.requiredDataText" type="textarea" :rows="2" class="mono" data-test="stage-required-input" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="stageOpen = false">取消</el-button>
        <ActionButton rule-id="stage.create" label="创建销售阶段" :loading="stageSaving" test-id="submit-stage-create" @click="submitStageCreate" />
      </template>
    </el-dialog>

    <!-- 流程启停原因弹窗 -->
    <el-dialog v-model="pipeActOpen" :title="`流程${pipeActOpt?.label || ''}（${pipeActOpt?.act || ''}）`" width="480px">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

      <el-input v-model="pipeActReason" type="textarea" :rows="3" maxlength="500" data-test="pipe-act-reason" />
      <template #footer>
        <el-button @click="pipeActOpen = false">取消</el-button>
        <el-button type="primary" :disabled="!pipeActReason.trim()" data-test="submit-pipe-act" @click="submitPipeAction">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.pipeline-layout {
  display: grid;
  grid-template-columns: 270px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
@media (max-width: 1050px) {
  .pipeline-layout {
    grid-template-columns: 1fr;
  }
}
.pipe-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.pipe-item {
  text-align: left;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  padding: 10px 12px;
  background: #fff;
  cursor: pointer;
}
.pipe-item.active {
  border-color: #1553c7;
  background: #eef4ff;
}
.stage-lanes {
  display: flex;
  gap: 12px;
  overflow-x: auto;
  padding-bottom: 10px;
}
.stage-card {
  min-width: 230px;
  border: 1px solid var(--color-border);
  border-top: 4px solid #1553c7;
  border-radius: 8px;
  padding: 14px;
  background: #fff;
}
.stage-card.terminal {
  border-top-color: #64748b;
  background: #f8fafc;
}
.stage-sort {
  font-size: 12px;
  color: #64748b;
}
</style>
