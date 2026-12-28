import { defineStore } from 'pinia'
import * as apiKnowledge from '@/lib/apiKnowledge'
import { sanitizeKbHtml } from '@/lib/knowledgeRules'
import type { KbAttachmentViewItem } from '@/lib/apiKnowledge'

export interface KbReaderViewState {
  revisionId: string
  entryId: string | null
  title: string
  body: string
  safeBody: string
  attachments: KbAttachmentViewItem[]
  usageId: string | null
  code?: string
  revision?: number
}

export const useKnowledgeStore = defineStore('knowledge', {
  state: () => ({
    /** 跨页面失效信号：停用 022、归档 025、回收 026、撤回 010、下架 036 或撤权错误后递增，触发各页重拉与清空本地视图 */
    cacheEpoch: 0,
    lastInvalidationReason: '',
    readerView: null as KbReaderViewState | null,
    readerLoading: false,
    readerError: null as unknown,
    readerSeq: 0,
  }),
  actions: {
    invalidateAll(reason: string): void {
      this.cacheEpoch += 1
      this.lastInvalidationReason = reason
      this.readerSeq += 1
      this.readerView = null
      this.readerError = null
      this.readerLoading = false
    },
    clearReaderView(): void {
      this.readerSeq += 1
      this.readerView = null
      this.readerError = null
      this.readerLoading = false
    },
    /**
     * 加载员工正文 019：先清空上一篇正文/title/usage_id 再请求，防串稿；
     * 返回时核对序号 seq 与当前 readerSeq 一致才写入，慢响应绝不覆盖新上下文。
     */
    async loadStaffReader(revisionId: string): Promise<boolean> {
      const seq = ++this.readerSeq
      this.readerView = null
      this.readerError = null
      this.readerLoading = true
      try {
        const res = await apiKnowledge.readStaffKnowledge(revisionId)
        if (seq !== this.readerSeq) return false
        const d = res.data
        this.readerView = {
          revisionId: d.revision_id || revisionId,
          entryId: typeof d.entry_id === 'string' ? d.entry_id : null,
          title: d.title,
          body: d.body,
          safeBody: sanitizeKbHtml(d.body),
          attachments: Array.isArray(d.attachments) ? d.attachments : [],
          usageId: typeof d.usage_id === 'string' ? d.usage_id : null,
          code: typeof d.code === 'string' ? d.code : undefined,
          revision: typeof d.revision === 'number' ? d.revision : undefined,
        }
        this.readerLoading = false
        return true
      } catch (err) {
        if (seq !== this.readerSeq) return false
        this.readerView = null
        this.readerLoading = false
        this.readerError = err
        const code = err && typeof err === 'object' && 'code' in err ? String((err as { code?: unknown }).code) : ''
        if (code === '11_019_KB_UNAVAILABLE' || code === '11_069_ENTRY_HIDDEN') {
          this.cacheEpoch += 1
          this.lastInvalidationReason = '阅读返回不可访问，已清空缓存视图并联动刷新列表'
        }
        return false
      }
    },
  },
})
