import { ElMessageBox } from 'element-plus'

export async function confirmDiscardIfDirty(dirty: boolean): Promise<boolean> {
  if (!dirty) return true
  try {
    await ElMessageBox.confirm(
      '当前有尚未保存的修改，关闭后本次输入将丢失。确定放弃修改并关闭吗？',
      '存在未保存变更',
      {
        confirmButtonText: '放弃修改并关闭',
        cancelButtonText: '继续编辑',
        type: 'warning',
        autofocus: false,
      },
    )
    return true
  } catch {
    return false
  }
}
