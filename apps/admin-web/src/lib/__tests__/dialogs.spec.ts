import { beforeEach, describe, expect, it, vi } from 'vitest'
import { confirmDiscardIfDirty } from '../dialogs'
import { ElMessageBox } from 'element-plus'

vi.mock('element-plus', () => ({
  ElMessageBox: {
    confirm: vi.fn(),
  },
}))

describe('脏表单关闭确认（公共交互规范：关闭未保存抽屉须确认）', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('非脏表单无需弹窗直接允许关闭', async () => {
    expect(await confirmDiscardIfDirty(false)).toBe(true)
    expect(ElMessageBox.confirm).not.toHaveBeenCalled()
  })

  it('脏表单在用户确认时允许关闭，取消或 Esc 时阻止关闭', async () => {
    vi.mocked(ElMessageBox.confirm).mockResolvedValueOnce('confirm' as never)
    expect(await confirmDiscardIfDirty(true)).toBe(true)
    vi.mocked(ElMessageBox.confirm).mockRejectedValueOnce('cancel')
    expect(await confirmDiscardIfDirty(true)).toBe(false)
  })
})
