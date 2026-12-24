<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import { settingsApi } from '@/lib/api'
import type { Shift, SysCalendar, SysCalendarDay } from '@/types/api'
import { TIMEZONES } from '@/lib/api'
import { buildMonthGrid, formatDateTime, todayInBusinessTz } from '@/lib/time'
import { validateShifts, weekdayLabel } from '@/lib/validators'
import { useSessionStore } from '@/stores/session'
import PageHeader from '@/components/PageHeader.vue'
import StatusPill from '@/components/StatusPill.vue'
import ErrorBanner from '@/components/ErrorBanner.vue'
import EmptyBlock from '@/components/EmptyBlock.vue'

const session = useSessionStore()

const calendars = ref<SysCalendar[]>([])
const days = ref<SysCalendarDay[]>([])
const loading = ref(false)
const daysLoading = ref(false)
const error = ref<unknown>(null)
const daysError = ref<unknown>(null)

const selectedCalendarId = ref('')
const monthValue = ref(todayInBusinessTz(new Date()).slice(0, 7))
const onlyCurrentMonth = ref(false)

const selectedCalendar = computed(() =>
  calendars.value.find((c) => c.id === selectedCalendarId.value) || null,
)

const selectedDays = computed(() =>
  selectedCalendarId.value ? days.value.filter((d) => d.calendar_id === selectedCalendarId.value) : [],
)
const dayMap = computed(() => new Map(selectedDays.value.map((d) => [d.work_date.slice(0, 10), d])))

const monthCells = computed(() => {
  const [y, m] = monthValue.value.split('-').map(Number)
  return buildMonthGrid(y || 2026, m || 12)
})

const weekPlan = computed<Shift[]>(() => {
  const wp = selectedCalendar.value?.week_plan
  return Array.isArray(wp) ? wp : []
})

function shiftsForWeekday(wd: number): Shift[] {
  return weekPlan.value.filter((s) => Number(s.weekday) === wd).sort((a, b) => a.start.localeCompare(b.start))
}

function formatShifts(shifts: Shift[] | null | undefined): string {
  if (!Array.isArray(shifts) || !shifts.length) return '—'
  return shifts
    .slice()
    .sort((a, b) => a.start.localeCompare(b.start))
    .map((s) => `${s.start}-${s.end}`)
    .join('、')
}

interface CellInfo {
  text: string
  isException: boolean
  workday: boolean
}

function cellInfo(date: string, weekday: number): CellInfo {
  const ex = dayMap.value.get(date)
  if (ex) {
    return {
      text: ex.is_workday ? '调休上班' : '节假日休息',
      isException: true,
      workday: ex.is_workday,
    }
  }
  const ws = shiftsForWeekday(weekday)
  if (ws.length) {
    return { text: ws[0]!.start + ' 起', isException: false, workday: true }
  }
  return { text: weekday >= 6 ? '周末' : '未排班', isException: false, workday: false }
}

const filteredDayRows = computed(() => {
  const list = onlyCurrentMonth.value
    ? selectedDays.value.filter((d) => d.work_date.slice(0, 7) === monthValue.value)
    : selectedDays.value
  return list.slice().sort((a, b) => b.work_date.localeCompare(a.work_date))
})

// 新建日历版本
const createVisible = ref(false)
const createForm = reactive({ code: '', timezone: 'Asia/Shanghai', valid_from: todayInBusinessTz(new Date()) })
const createShifts = ref<Shift[]>([])
const createError = ref<unknown>(null)
const createFieldError = ref('')
const createSaving = ref(false)

// 例外日表单
const exceptionForm = reactive({
  work_date: todayInBusinessTz(new Date()),
  is_workday: false,
  reason: '',
})
const exceptionShifts = ref<Shift[]>([])
const exceptionError = ref<unknown>(null)
const exceptionFieldError = ref('')
const exceptionSaving = ref(false)

const exceptionSubmitDisabled = computed(() => {
  if (!selectedCalendar.value || selectedCalendar.value.locked) return true
  if (!exceptionForm.work_date || !exceptionForm.reason.trim()) return true
  return exceptionSaving.value
})

watch(selectedCalendarId, () => {
  void loadDays()
})

watch(
  () => exceptionForm.work_date,
  (val) => {
    const parts = val?.split('-').map(Number)
    if (parts && parts.length === 3 && !Number.isNaN(parts[2])) {
      const d = new Date(Date.UTC(parts[0]!, parts[1]! - 1, parts[2]!))
      const jsWd = d.getUTCDay()
      const wd = jsWd === 0 ? 7 : jsWd
      defaultExceptionShiftsForWeekday(wd)
    }
  },
)

function defaultExceptionShiftsForWeekday(wd: number) {
  const base = shiftsForWeekday(wd)
  exceptionShifts.value = (base.length ? base : [{ weekday: wd, start: '09:00', end: '18:00' }]).map((s) => ({
    weekday: wd,
    start: s.start,
    end: s.end,
  }))
}

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    calendars.value = await settingsApi.calendars()
    if (selectedCalendarId.value && !calendars.value.some((c) => c.id === selectedCalendarId.value)) {
      selectedCalendarId.value = ''
    }
    if (!selectedCalendarId.value && calendars.value.length) {
      const unlocked = calendars.value.find((c) => !c.locked) || calendars.value[0]!
      selectedCalendarId.value = unlocked.id
      if (unlocked.valid_from) monthValue.value = String(unlocked.valid_from).slice(0, 7)
      syncExceptionFormDefaults()
    }
  } catch (err) {
    error.value = err
    calendars.value = []
  } finally {
    loading.value = false
  }
  await loadDays()
}

async function loadDays() {
  daysError.value = null
  if (!selectedCalendarId.value) {
    days.value = []
    return
  }
  daysLoading.value = true
  try {
    days.value = await settingsApi.calendarDays()
  } catch (err) {
    days.value = []
    daysError.value = err
  } finally {
    daysLoading.value = false
  }
}

function syncExceptionFormDefaults() {
  const cal = selectedCalendar.value
  if (cal?.valid_from) {
    exceptionForm.work_date = String(cal.valid_from).slice(0, 10)
  }
  exceptionForm.reason = ''
  defaultExceptionShiftsForWeekday(6)
  // 用所选日期星期生成默认班次
  const parts = exceptionForm.work_date.split('-').map(Number)
  const jsWd = new Date(Date.UTC(parts[0]!, parts[1]! - 1, parts[2]!)).getUTCDay()
  defaultExceptionShiftsForWeekday(jsWd === 0 ? 7 : jsWd)
}

onMounted(() => {
  void loadAll()
})

function standardShifts(): Shift[] {
  const out: Shift[] = []
  for (let wd = 1; wd <= 5; wd += 1) out.push({ weekday: wd, start: '09:00', end: '18:00' })
  return out
}

function openCreate(baseFromSelected = false) {
  createForm.code = baseFromSelected ? selectedCalendar.value?.code || '' : ''
  createForm.timezone = baseFromSelected ? selectedCalendar.value?.timezone || 'Asia/Shanghai' : 'Asia/Shanghai'
  createForm.valid_from = todayInBusinessTz(new Date())
  createShifts.value = baseFromSelected ? weekPlan.value.map((s) => ({ ...s })) : standardShifts()
  if (!createShifts.value.length) createShifts.value = standardShifts()
  createError.value = null
  createFieldError.value = ''
  createVisible.value = true
}

async function submitCreate() {
  createError.value = null
  createFieldError.value = ''
  const v = validateShifts(createShifts.value, true)
  if (!createForm.code.trim() || !createForm.valid_from || !v.ok) {
    createFieldError.value = !createForm.code.trim()
      ? '请填写日历编码 code'
      : !createForm.valid_from
        ? '请选择启用日期 valid_from'
        : v.message || '班次不合法'
    return
  }
  createSaving.value = true
  try {
    const res = await settingsApi.createCalendar({
      code: createForm.code.trim(),
      timezone: createForm.timezone,
      valid_from: createForm.valid_from,
      shifts: createShifts.value.map((s) => ({ weekday: Number(s.weekday), start: s.start, end: s.end })),
    })
    createVisible.value = false
    selectedCalendarId.value = res.id
    await loadAll()
    selectedCalendarId.value = res.id
    ElMessage.success(`日历版本已创建（rev ${res.revision}）；同编码旧版本已自动锁定并复制例外日`)
  } catch (err) {
    createError.value = err
  } finally {
    createSaving.value = false
  }
}

function selectCell(date: string) {
  exceptionForm.work_date = date
  const existing = dayMap.value.get(date)
  exceptionForm.is_workday = existing ? existing.is_workday : false
  exceptionForm.reason = existing?.reason || ''
  if (existing?.shifts?.length) exceptionShifts.value = existing.shifts.map((s) => ({ weekday: s.weekday, start: s.start, end: s.end }))
}

function addExceptionShift() {
  exceptionShifts.value.push({ weekday: 6, start: '09:00', end: '12:00' })
}

async function submitException() {
  const cal = selectedCalendar.value
  if (!cal || cal.locked) return
  exceptionError.value = null
  exceptionFieldError.value = ''
  if (!exceptionForm.reason.trim()) {
    exceptionFieldError.value = '请填写例外日依据 reason'
    return
  }
  let shiftsPayload: Shift[] | null = null
  if (exceptionForm.is_workday) {
    const v = validateShifts(exceptionShifts.value, true)
    if (!v.ok) {
      exceptionFieldError.value = v.message || '工作日必须提供不重叠班次'
      return
    }
    // 服务端按班次自身 weekday 字段校验，保持用户设置，若行 weekday 非所选日期则归一为该日星期也可，这里保留行 weekday（1~7 合法）
    shiftsPayload = exceptionShifts.value.map((s) => ({ weekday: Number(s.weekday), start: s.start, end: s.end }))
  } else {
    shiftsPayload = null
  }

  exceptionSaving.value = true
  try {
    const res = await settingsApi.saveException(cal.id, cal.row_version, {
      work_date: exceptionForm.work_date,
      is_workday: exceptionForm.is_workday,
      shifts: shiftsPayload,
      reason: exceptionForm.reason.trim(),
    })
    ElMessage.success(`例外日 ${res.work_date} 已保存（例外行 v${res.row_version}），日历版本行版本已递增`)
    // 例外保存会使 sys_calendar.row_version 递增，必须同步刷新日历与例外列表
    const [cals] = await Promise.all([settingsApi.calendars(), loadDays()])
    calendars.value = cals
  } catch (err) {
    exceptionError.value = err
  } finally {
    exceptionSaving.value = false
  }
}
</script>

<template>
  <div class="page-wrap">
    <PageHeader
      title="工作日历与例外日"
      ui-code="UI-15-05"
      description="G19 例外日覆盖、版本锁定与班次校验；新版本复制既有例外并锁定旧版"
    >
      <template #breadcrumb>系统设置 / 工作日历与例外日</template>
      <template #actions>
        <el-button :loading="loading" @click="loadAll">刷新</el-button>
        <el-button v-if="session.can('API-15-006') && selectedCalendar" plain @click="openCreate(true)">基于当前版本新建版本</el-button>
        <el-button v-if="session.can('API-15-006')" type="primary" data-test="create-calendar-btn" @click="openCreate(false)">建立日历版本</el-button>
      </template>
    </PageHeader>

    <ErrorBanner :error="error" @close="error = null" @retry="loadAll" />

    <div class="panel">
      <div class="query-bar">
        <el-select v-model="selectedCalendarId" filterable placeholder="选择工作日历版本" style="width: 420px; max-width: 100%" data-test="calendar-select">
          <el-option
            v-for="c in calendars"
            :key="c.id"
            :label="`${c.code} · rev ${c.revision}（${c.timezone} · ${c.locked ? '已锁定' : '可编辑例外'}）`"
            :value="c.id"
          />
        </el-select>
        <template v-if="selectedCalendar">
          <StatusPill :value="selectedCalendar.locked ? 'locked' : 'active'" :label="selectedCalendar.locked ? '已锁定' : '当前可配置例外'" />
          <span class="mono muted" style="font-size: 12px">row_version=v{{ selectedCalendar.row_version }}</span>
        </template>
      </div>

      <el-alert
        v-if="selectedCalendar?.locked"
        type="warning"
        show-icon
        :closable="false"
        title="该日历版本已锁定（已有更新版本或已被引用），不能写入例外日（15_129_CALENDAR_LOCKED）。请选择未锁定版本或点击「基于当前版本新建版本」。"
      />

      <template v-if="selectedCalendar">
        <el-descriptions :column="3" border size="small" style="margin: 14px 0 16px">
          <el-descriptions-item label="日历编码">{{ selectedCalendar.code }}</el-descriptions-item>
          <el-descriptions-item label="版本">rev {{ selectedCalendar.revision }}</el-descriptions-item>
          <el-descriptions-item label="业务时区">{{ selectedCalendar.timezone }}</el-descriptions-item>
          <el-descriptions-item label="启用日期">{{ String(selectedCalendar.valid_from).slice(0, 10) }}</el-descriptions-item>
          <el-descriptions-item label="更新时间">{{ formatDateTime(selectedCalendar.updated_at) }}</el-descriptions-item>
          <el-descriptions-item label="基础版本">{{ selectedCalendar.based_on ? String(selectedCalendar.based_on).slice(0, 8) + '…' : '初始版本' }}</el-descriptions-item>
        </el-descriptions>

        <div class="calendar-layout">
          <div>
            <div class="panel-title">
              <span>月历视图（点击日期填入右侧例外表单）</span>
              <el-input v-model="monthValue" type="month" style="width: 150px" />
            </div>
            <div class="calendar-grid" role="grid" aria-label="工作日历月视图">
              <div v-for="wd in [1, 2, 3, 4, 5, 6, 7]" :key="`h-${wd}`" class="calendar-head" role="columnheader">周{{ weekdayLabel(wd) }}</div>
              <button
                v-for="cell in monthCells"
                :key="cell.date"
                type="button"
                role="gridcell"
                class="calendar-cell"
                :class="{ out: !cell.inMonth, selected: cell.date === exceptionForm.work_date }"
                :aria-label="`${cell.date}：${cellInfo(cell.date, cell.weekday).text}`"
                @click="selectCell(cell.date)"
              >
                <strong>{{ cell.day }}</strong>
                <span
                  class="tag-mini"
                  :style="cellInfo(cell.date, cell.weekday).isException ? `color:${cellInfo(cell.date, cell.weekday).workday ? '#116341' : '#A32032'}` : ''"
                >
                  {{ cell.inMonth ? cellInfo(cell.date, cell.weekday).text : '' }}
                </span>
              </button>
            </div>
            <div class="muted" style="font-size: 12px; margin-top: 8px">图例：默认周计划无标记；例外覆盖以「调休上班 / 节假日休息」标识（绿色为调休工作日，红色为节假日）。</div>
          </div>

          <div>
            <div class="panel-title">周班次模板（只读）</div>
            <el-table :data="[1, 2, 3, 4, 5, 6, 7]" size="small">
              <el-table-column label="星期" width="80">
                <template #default="{ row }">周{{ weekdayLabel(row) }}</template>
              </el-table-column>
              <el-table-column label="班次时段">
                <template #default="{ row }">{{ formatShifts(shiftsForWeekday(row)) === '—' ? '休息日' : formatShifts(shiftsForWeekday(row)) }}</template>
              </el-table-column>
            </el-table>
            <div class="muted" style="font-size: 12px; margin-top: 8px">已引用或已锁定的版本不直接覆盖周班次；修改默认班次请新建日历版本（历史工单与在途审批沿用原日历）。</div>
          </div>
        </div>

        <el-divider />

        <div class="exception-layout">
          <div>
            <el-alert
              v-if="daysError"
              type="warning"
              show-icon
              :closable="false"
              title="例外日列表读取受限（不影响上方写入接口提交，但月历标记与明细暂无法从接口回显）"
              style="margin-bottom: 12px; align-items: flex-start"
            >
              <div style="font-size: 12px">
                {{ daysError instanceof Error ? daysError.message : '读取被拒绝' }}。后端记录列表将资源标识为 <span class="mono">sys_calendar_day</span> 鉴权，而权限目录与预置角色规则登记在 <span class="mono">sys_calendar.list_day</span> 下（403），已登记契约缺口 B1-FE-GAP，待后端对齐资源映射后自动恢复回显。
              </div>
            </el-alert>
            <div class="panel-title">
              <span>例外日明细（{{ filteredDayRows.length }}）</span>
              <el-checkbox v-model="onlyCurrentMonth">仅看当前月 {{ monthValue }}</el-checkbox>
            </div>
            <el-table v-if="filteredDayRows.length || daysLoading" :data="filteredDayRows" v-loading="daysLoading" size="small" max-height="420">
              <el-table-column label="日期" width="110">
                <template #default="{ row }">{{ String(row.work_date).slice(0, 10) }}</template>
              </el-table-column>
              <el-table-column label="类型" width="115">
                <template #default="{ row }">
                  <StatusPill :value="row.is_workday ? 'active' : 'disabled'" :label="row.is_workday ? '调休工作日' : '休息/节假日'" />
                </template>
              </el-table-column>
              <el-table-column label="班次" min-width="140">
                <template #default="{ row }">{{ row.is_workday ? formatShifts(row.shifts) : '无班次' }}</template>
              </el-table-column>
              <el-table-column prop="reason" label="依据" min-width="140" show-overflow-tooltip />
              <el-table-column label="操作" width="80">
                <template #default="{ row }">
                  <el-button size="small" link type="primary" @click="selectCell(String(row.work_date).slice(0, 10)); monthValue = String(row.work_date).slice(0, 7)">载入</el-button>
                </template>
              </el-table-column>
            </el-table>
            <EmptyBlock v-else description="该日历暂无例外日" />
          </div>

          <div class="panel" style="background: #F7F9FD; padding: 16px">
            <div style="font-weight: 600; margin-bottom: 12px">配置例外日（G19 / API-15-129）</div>
            <ErrorBanner :error="exceptionError" @close="exceptionError = null" @retry="loadAll" />
            <el-form label-position="top">
              <el-form-item label="例外日期 work_date（必填）" required>
                <el-input v-model="exceptionForm.work_date" type="date" data-test="exception-date" />
              </el-form-item>
              <el-form-item label="当日类型" required>
                <el-radio-group v-model="exceptionForm.is_workday" @change="(v: string | number | boolean | undefined) => { if (v === true) defaultExceptionShiftsForWeekday(6) }">
                  <el-radio :value="false">休息日 / 节假日</el-radio>
                  <el-radio :value="true">调休工作日（须有班次）</el-radio>
                </el-radio-group>
              </el-form-item>

              <template v-if="exceptionForm.is_workday">
                <div class="muted" style="font-size: 12px; margin-bottom: 6px">当日班次（HH:mm，不得重叠，开始须早于结束）</div>
                <div v-for="(s, idx) in exceptionShifts" :key="idx" style="display: grid; grid-template-columns: 1fr 1fr 56px; gap: 8px; margin-bottom: 8px">
                  <el-input v-model="s.start" type="time" step="60" />
                  <el-input v-model="s.end" type="time" step="60" />
                  <el-button link type="danger" :disabled="exceptionShifts.length <= 1" @click="exceptionShifts.splice(idx, 1)">删</el-button>
                </div>
                <el-button size="small" plain style="margin-bottom: 12px" @click="addExceptionShift">+ 添加时段</el-button>
              </template>

              <el-form-item label="依据原因 reason（必填，1~180 字）" required>
                <el-input v-model="exceptionForm.reason" type="textarea" :rows="2" maxlength="180" show-word-limit placeholder="如 国庆调休：周六上班" data-test="exception-reason" />
              </el-form-item>
            </el-form>

            <div v-if="exceptionFieldError" class="text-danger" style="font-size: 12px; margin-bottom: 8px">{{ exceptionFieldError }}</div>
            <el-button
              v-if="session.can('API-15-129')"
              type="primary"
              :loading="exceptionSaving"
              :disabled="exceptionSubmitDisabled"
              data-test="save-exception-btn"
              @click="submitException"
            >
              {{ selectedCalendar.locked ? '版本已锁定不可写入' : '保存例外日配置' }}
            </el-button>
          </div>
        </div>
      </template>

      <EmptyBlock
        v-else-if="!loading"
        description="尚未建立工作日历，请先建立工作日历版本（例：CN_WORK · 周一至周五 09:00-18:00）"
        :can-create="session.can('API-15-006')"
        create-label="建立工作日历版本"
        @create="openCreate(false)"
      />
    </div>

    <el-drawer v-model="createVisible" title="建立工作日历版本（API-15-006）" size="640px" :close-on-click-modal="false" destroy-on-close>
      <ErrorBanner :error="createError" @close="createError = null" />
      <el-form label-position="top">
        <div style="display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 12px">
          <el-form-item label="日历编码 code" required>
            <el-input v-model="createForm.code" maxlength="48" placeholder="如 CN_STD" />
          </el-form-item>
          <el-form-item label="时区 timezone" required>
            <el-select v-model="createForm.timezone">
              <el-option v-for="tz in TIMEZONES" :key="tz" :label="tz" :value="tz" />
            </el-select>
          </el-form-item>
          <el-form-item label="启用日期 valid_from" required>
            <el-input v-model="createForm.valid_from" type="date" />
          </el-form-item>
        </div>
      </el-form>

      <div class="panel-title">周班次明细 shifts</div>
      <div v-for="(s, idx) in createShifts" :key="idx" style="display: grid; grid-template-columns: 110px 1fr 1fr 60px; gap: 8px; margin-bottom: 8px; align-items: center">
        <el-select v-model="s.weekday">
          <el-option v-for="wd in [1, 2, 3, 4, 5, 6, 7]" :key="wd" :label="`周${weekdayLabel(wd)}`" :value="wd" />
        </el-select>
        <el-input v-model="s.start" type="time" step="60" />
        <el-input v-model="s.end" type="time" step="60" />
        <el-button link type="danger" @click="createShifts.splice(idx, 1)">删除</el-button>
      </div>
      <el-button size="small" plain @click="createShifts.push({ weekday: 6, start: '09:00', end: '12:00' })">+ 添加班次行</el-button>
      <div v-if="createFieldError" class="text-danger" style="font-size: 12px; margin-top: 12px">{{ createFieldError }}</div>
      <div class="muted" style="font-size: 12px; margin-top: 12px">
        同编码再次创建会自动递增 revision，锁定上一版本（locked=true）并复制既有例外日；提交版本版本号由服务端生成。
      </div>
      <template #footer>
        <el-button :disabled="createSaving" @click="createVisible = false">取消</el-button>
        <el-button type="primary" :loading="createSaving" data-test="submit-calendar-btn" @click="submitCreate">创建日历版本</el-button>
      </template>
    </el-drawer>
  </div>
</template>

<style scoped>
.calendar-layout {
  display: grid;
  grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr);
  gap: 20px;
  align-items: start;
}

.exception-layout {
  display: grid;
  grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr);
  gap: 20px;
  align-items: start;
}

@media (max-width: 1279px) {
  .calendar-layout,
  .exception-layout {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
