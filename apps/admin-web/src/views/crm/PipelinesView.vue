<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import { listRecords } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { STANDARD_STAGE_REFERENCE } from '@/lib/b2Catalog'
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
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="销售流程配置" ui-code="UI-02-09" description="销售流程/阶段（crm_pipeline / crm_stage）与商机生命周期状态机（SM0223-1 open/paused/won/lost）分开建模；已建商机固定原流程">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 销售流程配置</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button size="small" plain @click="router.push('/crm/opportunities')">前往商机看板</el-button>
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G15']" />

    <div class="pipeline-layout">
      <div class="panel">
        <div class="panel-title" style="font-size: 15px">流程版本（只读）</div>
        <div class="actions-row" style="margin-bottom: 12px">
          <el-tooltip content="流程新建 API-02-028 未挂载（B2-FE-G15）" placement="top"><span><el-button size="small" type="primary" disabled>新建流程版本</el-button></span></el-tooltip>
          <el-tooltip content="流程启停 API-02-065/066 未挂载（B2-FE-G15）" placement="top"><span><el-button size="small" disabled>启停</el-button></span></el-tooltip>
        </div>
        <div class="pipe-list">
          <button v-for="p in pipelines" :key="str(p, 'id')" type="button" :class="['pipe-item', { active: selectedPipeline === str(p, 'id') }]" @click="selectedPipeline = str(p, 'id')">
            <div><strong>{{ p.name }}</strong> <el-tag size="small" effect="plain">V{{ p.revision }}</el-tag></div>
            <div class="mono muted" style="font-size: 11px">{{ p.code }}</div>
            <StatusPill :value="p.enabled ? 'active' : 'disabled'" :label="p.enabled ? '启用' : '停用（阻止新商机选用，不影响存量）'" />
          </button>
        </div>
        <EmptyBlock v-if="!pipelines.length && !loading" description="暂无流程数据（crm_pipeline 尚无记录且写接口未挂载）" />
      </div>

      <div class="panel">
        <div class="panel-title">阶段栏与节点约束 · {{ selectedPipelineRow?.name || '全部阶段' }}</div>
        <div v-if="currentStages.length" class="stage-lanes" data-test="stage-lanes">
          <div v-for="s in currentStages" :key="str(s, 'id')" class="stage-card" :class="{ terminal: s.outcome !== 'open' }">
            <div class="stage-sort">sort={{ s.sort }} · {{ s.outcome === 'open' ? '中间阶段' : s.outcome === 'won' ? '成交结局' : '输单结局' }}</div>
            <h3 style="margin: 6px 0">{{ s.name }}</h3>
            <div style="font-size: 18px; font-weight: 700; color: #1553C7">{{ ratioToPercentText(s.probability) }}</div>
            <div class="muted" style="font-size: 12px; margin-top: 4px">跳过失序：{{ s.skip_allowed ? '允许跳过' : '不允许跳过（需校验跳阶条件）' }}</div>
            <div class="muted" style="font-size: 11px; margin-top: 4px">必做资料 required_data：{{ JSON.stringify(s.required_data || {}) }}</div>
          </div>
        </div>
        <EmptyBlock v-else description="当前流程暂无阶段记录（后端初始阶段由流程配置种子/SQL 夹具提供，本批无写路由）" />

        <el-alert type="info" :closable="false" show-icon title="流程切换与存量约束" description="停用流程只阻止新商机选用，不迁移存量商机 stage_id；切换存量商机流程的映射接口未定义，本页不提供假切换按钮。" style="margin: 14px 0" />

        <el-divider content-position="left">正式需求 §2.12 标准软件销售默认阶段参考（未落库模板说明）</el-divider>
        <el-table :data="STANDARD_STAGE_REFERENCE" size="small" border>
          <el-table-column prop="sort" label="顺序" width="70" />
          <el-table-column prop="name" label="阶段名称" min-width="220" />
          <el-table-column label="成交概率" width="110"><template #default="{ row }">{{ ratioToPercentText(row.probability) }}</template></el-table-column>
          <el-table-column label="结局分类" width="110"><template #default="{ row }"><el-tag size="small" :type="row.outcome === 'open' ? 'primary' : 'warning'">{{ row.outcome }}</el-tag></template></el-table-column>
          <el-table-column label="触发规则说明" min-width="220">
            <template #default="{ row }">{{ row.outcome === 'won' ? '仅首份正式销售合同生效系统触发 A04/A05，禁手工赢单' : row.outcome === 'lost' ? '输单必填输单原因，非终态（但服务端当前未实现 a03 重激活，见 B2-FE-G10）' : '正常推进中间阶段' }}</template>
          </el-table-column>
        </el-table>
      </div>
    </div>

    <div class="muted" style="font-size: 12px">当前可见商机数（用于核对流程关联）：{{ opportunities.length }} · 概率接口按 1=100% 十进制字符串存储（0.6 = 60%），前端使用字符串十进制转换不经过浮点乘法。</div>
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
