<script setup lang="ts">
import { computed } from 'vue'
import type { CustomerQuoteView } from '@/lib/b2Logic'
import { findForbiddenQuoteKeys } from '@/lib/b2Logic'
import { ratioToPercentText, formatMoney } from '@/lib/decimal'
import { formatDateTime } from '@/lib/time'

const props = defineProps<{
  quote: CustomerQuoteView
  readonlyNote?: string
}>()

const leaks = computed(() => findForbiddenQuoteKeys(props.quote))
</script>

<template>
  <div class="quote-sheet" data-test="customer-quote-sheet">
    <el-alert v-if="leaks.length" type="error" :closable="false" show-icon :title="`检测到禁展示字段：${leaks.join(', ')}`" style="margin-bottom: 12px" />
    <div class="qs-header">
      <div>
        <div class="muted" style="font-size: 13px">报价编号</div>
        <h2 style="margin: 4px 0 8px; font-size: 22px">{{ quote.code }} · V{{ quote.revision }}</h2>
      </div>
      <div style="text-align: right">
        <div>有效期至：<strong>{{ quote.valid_until || '—' }}</strong></div>
        <div class="muted" style="margin-top: 4px; font-size: 13px">
          <span v-if="quote.confirmed_at && (quote.status === 'confirmed' || !quote.status)" data-test="quote-confirmed-at">客户确认时间：{{ formatDateTime(quote.confirmed_at) }}</span>
          <span v-else>当前状态：{{ quote.status || '待客户确认' }}</span>
        </div>
      </div>
    </div>

    <div class="qs-table-wrap">
      <table class="qs-table">
        <thead>
          <tr>
            <th>产品/服务名称</th>
            <th>数量</th>
            <th>单位</th>
            <th>单价</th>
            <th>税率</th>
            <th>含税金额</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(l, i) in quote.lines" :key="i">
            <td style="font-weight: 500">{{ l.title }}</td>
            <td>{{ l.qty }}</td>
            <td>{{ l.unit }}</td>
            <td>{{ formatMoney(l.unit_price) }}</td>
            <td>{{ ratioToPercentText(l.tax_rate) }}</td>
            <td>{{ formatMoney(l.amount) }}</td>
          </tr>
        </tbody>
        <tfoot>
          <tr>
            <td colspan="5" style="text-align: right; font-weight: 600">报价合计（{{ quote.status || '报价' }}）</td>
            <td style="font-weight: 700; color: #1553C7">{{ formatMoney(quote.total) }}</td>
          </tr>
        </tfoot>
      </table>
    </div>

    <div v-if="quote.terms.length" class="qs-terms">
      <h3 style="font-size: 15px; margin-bottom: 8px">商务条款</h3>
      <dl>
        <div v-for="t in quote.terms" :key="t.label" class="qs-term-row">
          <dt>{{ t.label }}</dt>
          <dd>{{ t.value }}</dd>
        </div>
      </dl>
    </div>

    <div class="qs-footer-bar">
      <div style="font-size: 13px; color: #33425E">
        <strong>提示：</strong>确认报价仅代表对本版本价格与商务条款的认可，<strong>不等同于已签署合同或成交</strong>；有效期至 {{ quote.valid_until || '—' }}（含当日）。
      </div>
      <div v-if="readonlyNote" class="readonly-pill">{{ readonlyNote }}</div>
      <el-tag v-else-if="quote.confirmed_at || quote.status === 'confirmed'" type="success">客户已确认（只读回读）</el-tag>
    </div>
  </div>
</template>

<style scoped>
.qs-header, .qs-footer-bar, .qs-terms, .qs-term-row dd {
  min-width: 0;
  overflow-wrap: anywhere;
}
.qs-term-row dd {
  flex: 1;
}
.quote-sheet {
  min-width: 0;
  background: #fff;
  border: 1px solid var(--color-border);
  border-radius: 10px;
  padding: 24px;
}
.qs-header {
  display: flex;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
  padding-bottom: 16px;
  border-bottom: 2px solid #17253d;
}
.qs-table-wrap {
  overflow-x: auto;
  max-width: 100%;
  margin-top: 16px;
}
.qs-table {
  width: 100%;
  border-collapse: collapse;
  min-width: 640px;
  font-size: 14px;
}
.qs-table th,
.qs-table td {
  border-bottom: 1px solid #e4e9f2;
  padding: 10px 12px;
  text-align: left;
}
.qs-table th {
  background: #f5f8fd;
  color: #33425e;
  font-weight: 600;
}
.qs-terms {
  margin-top: 20px;
}
.qs-term-row {
  display: flex;
  gap: 16px;
  padding: 6px 0;
}
.qs-term-row dt {
  width: 90px;
  color: #64748b;
  flex-shrink: 0;
}
.qs-term-row dd {
  margin: 0;
}
.qs-footer-bar {
  margin-top: 24px;
  padding: 16px;
  background: #f4f7fc;
  border-radius: 8px;
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 16px;
  flex-wrap: wrap;
}
.readonly-pill {
  background: #e8f1ff;
  color: #1553c7;
  padding: 6px 12px;
  border-radius: 6px;
  font-size: 12px;
  font-weight: 600;
}
</style>
