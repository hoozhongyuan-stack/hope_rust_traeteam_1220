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
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import RecordField from '@/components/b2/RecordField.vue'
import { listRecords, crmB2Api } from '@/lib/apiB2'
import { provideB2Context } from '@/composables/b2Context'
import { CONTACT_METHOD_KINDS, CONTACT_ROLES } from '@/lib/b2Catalog'
import { buildPatchContactBody, contactEmploymentActions } from '@/lib/b2Logic'
import type { TransitionOption } from '@/lib/b2Logic'
import { asRow, enumLabel, str, type Row } from '@/lib/b2Types'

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

// ---------------- PATCH 联系人资料/联系渠道（API-02-032） ----------------

const editOpen = ref(false)
const editRow = ref<Row | null>(null)
const editSaving = ref(false)
const editError = ref('')
const editForm = reactive({
  name: '',
  preferred: '',
  replaceMethods: false,
  methods: [{ kind: 'mobile', value: '' }] as Array<{ kind: string; value: string }>,
})

function openEditContact(row: Row) {
  editRow.value = row
  editForm.name = str(asRow(row.contact), 'name')
  editForm.preferred = str(asRow(row.contact), 'preferred')
  editForm.replaceMethods = false
  // 绝不把掩码 value 预填进替换表单，勾选后由用户录入全新明文渠道
  editForm.methods = [{ kind: 'mobile', value: '' }]
  editError.value = ''
  editOpen.value = true
}

async function submitEditContact() {
  editError.value = ''
  const row = editRow.value
  if (!row) return
  const contact = row.contact as Row
  const built = buildPatchContactBody(
    {
      name: editForm.name,
      preferred: editForm.preferred,
      replaceMethods: editForm.replaceMethods,
      methods: editForm.methods,
    },
    contact,
  )
  if (!built.ok) {
    editError.value = built.error || '无变更'
    return
  }
  const cid = str(contact, 'id')
  editSaving.value = true
  try {
    await ctx.runAction('contact.update', async () => {
      const freshContacts = await listRecords('crm-contact')
      const fresh = freshContacts.find((c) => str(c, 'id') === cid)
      return crmB2Api.patchContact(cid, built.body as { name?: string; preferred?: string; methods?: Array<{ kind: string; value: string }> }, Number(fresh?.row_version || contact.row_version || 1))
    }, {
      throwOnError: true,
      localBody: built.body,
      latestLoader: () => listRecords('crm-contact').then((rs) => rs.find((c) => str(c, 'id') === cid) || {}),
      retryTask: (nv) => crmB2Api.patchContact(cid, built.body as { name?: string; preferred?: string; methods?: Array<{ kind: string; value: string }> }, nv),
      fieldLabels: { name: '联系人姓名', preferred: '首选联系方式', methods: '联系渠道' },
      onSuccess: async () => {
        editOpen.value = false
        ElMessage.success('联系人资料已更新' + (editForm.replaceMethods ? '（联系渠道已按全量明文替换）' : '（未触碰原联系渠道）'))
        await loadAll()
      },
    })
  } catch (err) {
    editError.value = err instanceof Error ? err.message : String(err)
  } finally {
    editSaving.value = false
  }
}

// ---------------- SM0205-1 企业联系人关系核实/离职 ----------------

const empOpen = ref(false)
const empTarget = ref<{ row: Row; opt: TransitionOption } | null>(null)
const empReason = ref('')
const empLeftOn = ref('')
const empSaving = ref(false)
const empError = ref('')

function startEmpAction(row: Row, opt: TransitionOption) {
  empTarget.value = { row, opt }
  empReason.value = opt.reasonDefault
  empLeftOn.value = ''
  empError.value = ''
  empOpen.value = true
}

async function submitEmpAction() {
  empError.value = ''
  if (!empTarget.value) return
  const { row, opt } = empTarget.value
  if (!empReason.value.trim()) {
    empError.value = '请填写核实/离职原因（1~500 字）'
    return
  }
  const relId = str(row, 'id')
  empSaving.value = true
  try {
    await ctx.runAction(opt.ruleId, async () => {
      const freshList = await listRecords('crm-customer-contact')
      const fresh = freshList.find((x) => str(x, 'id') === relId)
      return crmB2Api.contactEmploymentAction(
        relId,
        opt.act,
        {
          reason: empReason.value.trim(),
          ...(empLeftOn.value ? { left_on: empLeftOn.value } : {}),
        },
        Number(fresh?.row_version || row.row_version || 1),
      )
    }, {
      throwOnError: true,
      onSuccess: async (res) => {
        empOpen.value = false
        const extra = res.revoke_hint ? '（revoke_hint=true：该离职关系已取消主联系人标记，门户成员撤权请在企业成员/账号管理中另行停用）' : ''
        ElMessage.success(`SM0205-1 关系状态已更新为 ${str(res, 'employment')}${extra}`)
        await loadAll()
      },
    })
  } catch (err) {
    empError.value = err instanceof Error ? err.message : String(err)
  } finally {
    empSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader title="联系人与企业关系" ui-code="UI-02-06" description="登记联系人不等于创建登录账号（G28）；支持 PATCH 修改姓名/首选方式与全量替换联系渠道（禁写掩码），SM0205-1 核实在职/登记离职已放开">
      <template #breadcrumb>员工 PC 后台 / CRM 客户管理 / 联系人与企业关系</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <ActionButton rule-id="customer.addContact" label="登记 / 关联联系人" test-id="open-add-contact-btn" @click="openAdd" />
      </template>
    </PageHeader>

    <ContractGapAlert :codes="['B2-FE-G09', 'B2-FE-G10', 'B2-FE-G25']" />

    <div class="panel">
      <div class="query-bar">
        <el-select v-model="customerId" filterable clearable placeholder="全部可见客户关系（或按客户筛选）" style="width: 340px" data-test="contact-customer-filter">
          <el-option v-for="c in customers" :key="str(c, 'id')" :value="str(c, 'id')" :label="`${str(c, 'code')} · ${str(c, 'name')}`" />
        </el-select>
        <el-input v-model="keyword" clearable placeholder="搜索联系人姓名 / 部门 / 职务" style="width: 240px" />
        <span class="muted" style="font-size: 12px">编辑渠道与离职请在每行「操作」列执行；left 离职为终态（后端无复职边）；换主联系人可通过「复用已有联系人 + 设为主要联系人」同事务切换。</span>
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
        <el-table-column label="操作" min-width="300" fixed="right">
          <template #default="{ row }">
            <div class="actions-row" style="gap: 4px" :data-test="`contact-row-ops-${row.id}`">
              <ActionButton rule-id="contact.update" label="编辑资料/渠道" size="small" link :test-id="`contact-edit-${row.id}`" @click="openEditContact(row)" />
              <template v-for="opt in contactEmploymentActions(row)" :key="opt.act">
                <ActionButton :rule-id="opt.ruleId" :label="opt.label" size="small" link :danger="opt.danger" :type="opt.danger ? 'danger' : 'primary'" :test-id="`contact-emp-${opt.act}-${row.id}`" @click="startEmpAction(row, opt)" />
              </template>
            </div>
          </template>
        </el-table-column>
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

    <!-- PATCH 联系人资料与联系渠道 -->
    <el-dialog v-model="editOpen" :title="`修改联系人资料与渠道 · ${str(asRow(editRow?.contact), 'name')}`" width="680px" style="max-width: calc(100vw - 32px)" data-test="contact-edit-dialog">
      <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />
      <div v-if="editError" class="field-error-msg" role="alert" data-test="contact-edit-error">{{ editError }}</div>
      <el-alert type="warning" :closable="false" show-icon title="联系渠道全量替换安全保护（防掩码覆盖）" description="服务端 PATCH methods 会先删除该联系人全部旧渠道再插入新渠道。因此默认「不替换渠道」（不发送 methods 字段），仅改姓名/首选方式；如需改电话/邮箱请勾选下方复选框并完整录入所有新渠道明文，严禁提交掩码值。" style="margin-bottom: 12px" />
      <el-form label-position="top" @submit.prevent="submitEditContact">
        <el-form-item label="姓名 name（1~100 字）"><el-input v-model="editForm.name" maxlength="100" data-test="edit-contact-name" /></el-form-item>
        <el-form-item label="首选联系方式说明 preferred（≤20 字，可清空）"><el-input v-model="editForm.preferred" maxlength="20" placeholder="如 mobile / email / wechat" data-test="edit-contact-preferred" /></el-form-item>
        <el-form-item label="联系渠道替换">
          <el-checkbox v-model="editForm.replaceMethods" data-test="edit-contact-replace-methods">重新录入并全量替换联系渠道（会删除旧渠道）</el-checkbox>
          <div class="muted" style="font-size: 12px">当前服务端列表中的旧渠道为默认掩码展示，不会自动写入替换表单。</div>
        </el-form-item>
        <template v-if="editForm.replaceMethods">
          <div style="width: 100%; display: flex; flex-direction: column; gap: 8px; margin-bottom: 12px">
            <div v-for="(m, i) in editForm.methods" :key="i" class="actions-row">
              <el-select v-model="m.kind" style="width: 150px" :data-test="`edit-method-kind-${i}`">
                <el-option v-for="k in CONTACT_METHOD_KINDS" :key="k.value" :label="k.label" :value="k.value" />
              </el-select>
              <el-input v-model="m.value" :data-test="`edit-method-value-${i}`" placeholder="输入完整明文手机号 / 邮箱 / 微信号" style="flex: 1" />
              <el-button size="small" :disabled="editForm.methods.length <= 1" @click="editForm.methods.splice(i, 1)">移除</el-button>
            </div>
            <div>
              <el-button size="small" plain :disabled="editForm.methods.length >= 10" data-test="edit-add-method-btn" @click="editForm.methods.push({ kind: 'email', value: '' })">+ 增加渠道（≤10）</el-button>
            </div>
          </div>
        </template>
      </el-form>
      <template #footer>
        <el-button @click="editOpen = false">取消</el-button>
        <ActionButton rule-id="contact.update" label="保存修改（PATCH）" :loading="editSaving" test-id="submit-contact-edit" @click="submitEditContact" />
      </template>
    </el-dialog>

    <!-- SM0205-1 在职核实 / 离职 -->
    <el-dialog v-model="empOpen" :title="`企业联系人关系 · ${empTarget?.opt.label || ''}`" width="520px" data-test="contact-emp-dialog">
      <div v-if="empError" class="field-error-msg" role="alert">{{ empError }}</div>
      <el-alert type="warning" :closable="false" show-icon title="离职状态不可逆（SM0205-1）" description="登记离职后 employment=left 终态、left_on 写入、main_flag 自动置为 false（取消主联系人标记）。left 终态后端不提供复职动作；门户账号撤权请按 revoke_hint 另行停用成员。" style="margin-bottom: 12px" />
      <el-form label-position="top" @submit.prevent="submitEmpAction">
        <el-form-item v-if="empTarget?.opt.needsLeftOn" label="离职日期 left_on（可选，默认当前业务时区日期）">
          <el-date-picker v-model="empLeftOn" type="date" value-format="YYYY-MM-DD" style="width: 100%" data-test="contact-left-on" />
        </el-form-item>
        <el-form-item label="原因 reason（1~500 字）" required>
          <el-input v-model="empReason" type="textarea" :rows="3" maxlength="500" data-test="contact-emp-reason" />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="empOpen = false">取消</el-button>
        <el-button type="primary" :loading="empSaving" :disabled="!empReason.trim()" data-test="submit-contact-emp" @click="submitEmpAction">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>
