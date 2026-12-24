<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessage, ElMessageBox } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from '@/components/b2/ActionButton.vue'
import ContractGapAlert from '@/components/b2/ContractGapAlert.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { CONTACT_METHOD_KINDS, CONTACT_ROLES } from '@/lib/b2Catalog'
import { enumLabel, str, type Row } from '@/lib/b2Types'

const route = useRoute()
const router = useRouter()
const ctx = provideB2Context()

const customers = ref<Row[]>([])
const relations = ref<Row[]>([])
const contacts = ref<Row[]>([])
const methods = ref<Row[]>([])
const loading = ref(true)
const error = ref<unknown>(null)

const customerId = ref(typeof route.query.customer === 'string' ? route.query.customer : '')
const keyword = ref('')
const addOpen = ref(false)
const addSaving = ref(false)
const addError = ref('')

const addForm = reactive({
  mode: 'new' as 'new' | 'existing',
  contact_id: '',
  name: '',
  roles: ['user'] as string[],
  main_flag: false,
  methods: [{ kind: 'mobile', value: '' }] as Array<{ kind: string; value: string }>,
})

const currentCustomer = computed(() => customers.value.find((c) => str(c, 'id') === customerId.value) || null)

const rows = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  return relations.value
    .filter((r) => !customerId.value || str(r, 'customer_id') === customerId.value)
    .map((r) => {
      const cid = str(r, 'contact_id')
      const contact = contacts.value.find((c) => str(c, 'id') === cid) || {}
      const mList = methods.value.filter((m) => str(m, 'contact_id') === cid)
      return { ...r, contact, mList }
    })
    .filter((r) => !kw || `${str(r.contact, 'name')} ${str(r, 'department')} ${str(r, 'job_title')}`.toLowerCase().includes(kw))
})

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    await Promise.all([
      ctx.guardedLoad('crm-customer', () => listRecords('crm-customer'), (r) => (customers.value = r)),
      ctx.guardedLoad('crm-customer-contact', () => listRecords('crm-customer-contact'), (r) => (relations.value = r), (e) => (error.value = e)),
      ctx.guardedLoad('crm-contact', () => listRecords('crm-contact'), (r) => (contacts.value = r)),
      ctx.guardedLoad('crm-contact-method', () => listRecords('crm-contact-method'), (r) => (methods.value = r)),
    ])
    if (!customerId.value && customers.value.length) customerId.value = str(customers.value[0], 'id')
  } finally {
    loading.value = false
  }
}
onMounted(loadAll)

function openAdd() {
  if (!customerId.value) {
    ElMessage.warning('请先在顶部选择要添加联系人的客户')
    return
  }
  Object.assign(addForm, {
    mode: 'new',
    contact_id: '',
    name: '',
    roles: ['user'],
    main_flag: false,
    methods: [{ kind: 'mobile', value: '' }],
  })
  addError.value = ''
  addOpen.value = true
}

function addMethodRow() {
  addForm.methods.push({ kind: 'email', value: '' })
}
function removeMethodRow(i: number) {
  if (addForm.methods.length <= 1) return
  addForm.methods.splice(i, 1)
}

async function submitAdd() {
  addError.value = ''
  if (!addForm.roles.length) {
    addError.value = '联系人角色 roles 至少选择一项（服务端要求非空数组）'
    return
  }
  const cleanMethods = addForm.methods
    .map((m) => ({ kind: m.kind, value: m.value.trim() }))
    .filter((m) => m.value.length > 0)

  if (addForm.mode === 'new' && !addForm.name.trim()) {
    addError.value = '新增自然人姓名 name 不能为空（或切换为复用已有联系人 contact_id）'
    return
  }
  if (addForm.mode === 'existing' && !addForm.contact_id.trim()) {
    addError.value = '复用已有联系人模式必须选择或输入 contact_id'
    return
  }

  if (addForm.main_flag) {
    const currentMain = relations.value.find((r) => str(r, 'customer_id') === customerId.value && r.main_flag)
    if (currentMain) {
      try {
        await ElMessageBox.confirm(
          `勾选「设为主要联系人」将在同一事务中替换该客户当前主联系人关系（row_id=${str(currentMain, 'id').slice(0, 8)}…）。确认继续？`,
          '主联系人切换确认',
          { type: 'warning' },
        )
      } catch {
        return
      }
    }
  }

  addSaving.value = true
  try {
    const body: Row = {
      ...(addForm.mode === 'existing' ? { contact_id: addForm.contact_id.trim() } : { name: addForm.name.trim() }),
      methods: cleanMethods,
      roles: addForm.roles,
      main_flag: Boolean(addForm.main_flag),
    }
    await ctx.runAction('customer.addContact', () =>
      crmB2Api.addContact(customerId.value, body, Number(currentCustomer.value?.row_version || 1)), {
        throwOnError: true,
        onSuccess: async () => {
          addOpen.value = false
          ElMessage.success('联系人/企业关系已登记（不会自动创建登录账号或授予门户权限）')
          await loadAll()
        },
      })
  } catch (err) {
    addError.value = err instanceof Error ? err.message : String(err)
  } finally {
    addSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="联系人与企业关系" ui-code="UI-02-06" description="登记联系人不等于创建登录账号（G28）；主联系人同事务切换；已有渠道/离职状态/提前撤权无接口项禁用说明（不拿 PATCH 200 冒充已改电话）">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 联系人与企业关系</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="customer.addContact" label="登记 / 关联联系人" test-id="open-add-contact-btn" @click="openAdd" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G13', 'B2-FE-G17']" />

    <div class="panel">
      <div class="query-bar">
        <el-select v-model="customerId" filterable clearable placeholder="全部可见客户关系（或按客户筛选）" style="width: 340px" data-test="contact-customer-filter">
          <el-option v-for="c in customers" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${str(c, 'name')}`" />
        </el-select>
        <el-input v-model="keyword" clearable placeholder="搜索联系人姓名 / 部门 / 职务" style="width: 240px" />
        <el-tooltip content="后端未挂载 PATCH /records/crm-contact/{id}，且电话不在 crm_contact 主表" placement="top">
          <span><el-button disabled>修改电话 / 邮箱 / 微信</el-button></span>
        </el-tooltip>
        <el-tooltip content="非新建状态换主联系人接口未提供（TBD-22）" placement="top"><span><el-button disabled>更换主联系人</el-button></span></el-tooltip>
        <el-tooltip content="离职状态机 SM0205-1 写接口未挂载（TBD-22；且 left 终态与复职 U1 冲突见 TBD-26）" placement="top"><span><el-button type="warning" plain disabled>标记离职 / 复职</el-button></span></el-tooltip>
      </div>

      <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

      <el-table :data="rows" v-loading="loading" row-key="id">
        <el-table-column label="联系人姓名" width="130" fixed="left">
          <template #default="{ row }">
            <strong>{{ str(row.contact, 'name') || '—' }}</strong>
            <div v-if="row.contact.account_id" class="muted" style="font-size: 11px">已关联门户账号</div>
          </template>
        </el-table-column>
        <el-table-column label="企业关系角色" min-width="180">
          <template #default="{ row }">
            <el-tag v-for="r in (Array.isArray(row.roles) ? row.roles : [])" :key="String(r)" size="small" style="margin: 2px">{{ enumLabel(r) }}</el-tag>
            <span v-if="row.main_flag" class="status-pill status-success" style="margin-left: 4px">主要联系人</span>
          </template>
        </el-table-column>
        <el-table-column label="部门 / 职务" min-width="150">
          <template #default="{ row }">{{ row.department || '—' }} / {{ row.job_title || '—' }}</template>
        </el-table-column>
        <el-table-column label="在职状态（只读）" width="115">
          <template #default="{ row }"><StatusPill :value="row.employment || 'unknown'" :label="enumLabel(row.employment || 'unknown')" /></template>
        </el-table-column>
        <el-table-column label="联系渠道（按字段权限与默认掩码）" min-width="290">
          <template #default="{ row }">
            <div v-if="row.mList.length">
              <div v-for="m in row.mList" :key="str(m, 'id')" style="font-size: 12px; margin: 2px 0">
                <el-tag size="small" effect="plain">{{ enumLabel(m.kind) }}</el-tag>
                <RecordField field="value" sensitive-channel :value="m.value" style="margin-left: 4px" />
              </div>
            </div>
            <span v-else class="muted">未登记渠道</span>
          </template>
        </el-table-column>
        <el-table-column label="其他备注" min-width="130"><template #default="{ row }">{{ str(row.contact, 'note') || '—' }}</template></el-table-column>
      </el-table>
      <EmptyBlock v-if="!rows.length && !loading" description="当前客户暂无联系人关系；点击「登记 / 关联联系人」添加（仅在有客户负责人/维护权限时显示）" :can-create="ctx.canDo('customer.addContact')" create-label="添加联系人" @create="openAdd" />
    </div>

    <!-- 登记 / 关联联系人 -->
    <el-dialog v-model="addOpen" :title="`登记客户联系人 · ${str(currentCustomer, 'name')}`" width="680px" style="max-width: calc(100vw - 32px)" data-test="add-contact-dialog">
      <el-alert type="info" :closable="false" show-icon title="G28 安全边界：联系人 ≠ 登录账号" description="登记或绑定联系人绝不自动创建 iam_account 或授予企业门户访问权；电话/微信相同也不直接认定为同一自然人。" style="margin-bottom: 12px" />
      <div v-if="addError" class="field-error-msg" role="alert" data-test="contact-add-error">{{ addError }}</div>

      <el-form label-position="top" @submit.prevent="submitAdd">
        <el-form-item label="登记方式（contact_id 与 name 二选一）">
          <el-radio-group v-model="addForm.mode">
            <el-radio-button value="new">新增自然人档案</el-radio-button>
            <el-radio-button value="existing">复用已有联系人（contact_id）</el-radio-button>
          </el-radio-group>
        </el-form-item>

        <el-form-item v-if="addForm.mode === 'new'" label="姓名 name（≤100）" required><el-input v-model="addForm.name" maxlength="100" data-test="new-contact-name" /></el-form-item>
        <el-form-item v-else label="已有联系人 contact_id" required>
          <el-select v-model="addForm.contact_id" filterable allow-create style="width: 100%" data-test="existing-contact-select">
            <el-option v-for="c in contacts" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'name')}（${str(c, 'id').slice(0, 8)}…）`" />
          </el-select>
        </el-form-item>

        <el-form-item label="联系渠道 methods（可选填；未填值行自动忽略）">
          <div style="width: 100%; display: flex; flex-direction: column; gap: 8px">
            <div v-for="(m, i) in addForm.methods" :key="i" class="actions-row">
              <el-select v-model="m.kind" style="width: 150px">
                <el-option v-for="k in CONTACT_METHOD_KINDS" :key="k.value" :label="k.label" :value="k.value" />
              </el-select>
              <el-input v-model="m.value" :data-test="`contact-method-${i}`" placeholder="手机号 / 微信号 / 邮箱等（服务端默认按 methods.value 策略保护）" style="flex: 1" />
              <el-button size="small" :disabled="addForm.methods.length <= 1" @click="removeMethodRow(i)">移除</el-button>
            </div>
            <div><el-button size="small" plain @click="addMethodRow">+ 增加一种联系渠道</el-button></div>
          </div>
        </el-form-item>

        <el-form-item label="业务角色 roles（多选必填）" required>
          <el-checkbox-group v-model="addForm.roles" data-test="contact-roles">
            <el-checkbox v-for="r in CONTACT_ROLES" :key="r.value" :value="r.value">{{ r.label }}</el-checkbox>
          </el-checkbox-group>
        </el-form-item>

        <el-form-item label="是否设为该客户主要联系人 main_flag">
          <el-switch v-model="addForm.main_flag" data-test="contact-main-flag" />
          <div class="muted" style="font-size: 12px">开启后服务端同事务解除该客户其他在职且未离职关系的主联系人标记（部分唯一索引保证最多一个）。</div>
        </el-form-item>
      </el-form>

      <template #footer>
        <el-button :disabled="addSaving" @click="addOpen = false">取消</el-button>
        <ActionButton rule-id="customer.addContact" label="提交登记" :loading="addSaving" test-id="submit-contact-btn" @click="submitAdd" />
      </template>
    </el-dialog>
  </div>
</template>
