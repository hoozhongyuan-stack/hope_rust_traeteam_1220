// REQ-01-1.7 / API-01-026~028：访客附件摘要计算与类型/大小边界校验（纯 TS，兼容纯 HTTP 非安全上下文无 crypto.subtle 场景）

export const PUBLIC_UPLOAD_MAX_BYTES = 2 * 1024 * 1024 // 2 MiB，与后端 PUBLIC_UPLOAD_MAX_BYTES 上限一致
export const PUBLIC_UPLOAD_MIMES = ['image/png', 'image/jpeg', 'text/plain', 'application/pdf'] as const
export const PUBLIC_UPLOAD_ACCEPT = '.png,.jpg,.jpeg,.txt,.pdf,image/png,image/jpeg,text/plain,application/pdf'

export const UPLOAD_MIME_LABELS: Record<string, string> = {
  'image/png': 'PNG 图片',
  'image/jpeg': 'JPG 图片',
  'text/plain': 'TXT 文本',
  'application/pdf': 'PDF 文档',
}

export function resolveUploadMime(file: { name: string; type?: string }): string {
  const t = (file.type || '').trim().toLowerCase()
  if (t) return t
  const lower = (file.name || '').toLowerCase()
  if (lower.endsWith('.png')) return 'image/png'
  if (lower.endsWith('.jpg') || lower.endsWith('.jpeg')) return 'image/jpeg'
  if (lower.endsWith('.txt')) return 'text/plain'
  if (lower.endsWith('.pdf')) return 'application/pdf'
  return 'application/octet-stream'
}

export function validateUploadCandidate(file: { name: string; size: number; type?: string }): { ok: true; mime: string } | { ok: false; mime: string; error: string } {
  const mime = resolveUploadMime(file)
  const name = (file.name || '').trim()
  if (!name || name.length > 255) return { ok: false, mime, error: '附件文件名无效（需 1～255 字符）' }
  if (!Number.isInteger(file.size) || file.size < 0) return { ok: false, mime, error: '附件大小读取异常，请重新选择文件' }
  if (file.size > PUBLIC_UPLOAD_MAX_BYTES) {
    return { ok: false, mime, error: `附件大小超过限制：最大支持 2MB（当前 ${(file.size / 1024 / 1024).toFixed(2)}MB），请压缩后重试` }
  }
  if (!PUBLIC_UPLOAD_MIMES.includes(mime as (typeof PUBLIC_UPLOAD_MIMES)[number])) {
    return { ok: false, mime, error: `不支持的附件类型（${mime}）：仅支持 PNG、JPG、TXT、PDF（错误码 01_026_FILE）` }
  }
  return { ok: true, mime }
}

export function readFileBytes(file: Blob & { arrayBuffer?: () => Promise<ArrayBuffer> }): Promise<Uint8Array> {
  if (typeof file.arrayBuffer === 'function') {
    return file.arrayBuffer().then((buf) => new Uint8Array(buf))
  }
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onerror = () => reject(new Error('file read failed'))
    reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer))
    reader.readAsArrayBuffer(file)
  })
}

export function bytesToBase64(bytes: Uint8Array): string {
  const chunkSize = 0x8000
  let binary = ''
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, Math.min(i + chunkSize, bytes.length))
    binary += String.fromCharCode(...slice)
  }
  return btoa(binary)
}

// 纯 TypeScript FIPS 180-4 SHA-256：不依赖 WebCrypto（非 HTTPS 且非 localhost 时 crypto.subtle 不可用）
const K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
])

function rotr(x: number, n: number): number {
  return (x >>> n) | (x << (32 - n))
}

export function sha256Hex(bytes: Uint8Array): string {
  const bitLenHi = Math.floor(bytes.length / 0x20000000)
  const bitLenLo = (bytes.length * 8) >>> 0
  const paddedLen = (((bytes.length + 9 + 63) >> 6) << 6)
  const msg = new Uint8Array(paddedLen)
  msg.set(bytes)
  msg[bytes.length] = 0x80
  const dv = new DataView(msg.buffer)
  dv.setUint32(paddedLen - 8, bitLenHi, false)
  dv.setUint32(paddedLen - 4, bitLenLo, false)

  let h0 = 0x6a09e667
  let h1 = 0xbb67ae85
  let h2 = 0x3c6ef372
  let h3 = 0xa54ff53a
  let h4 = 0x510e527f
  let h5 = 0x9b05688c
  let h6 = 0x1f83d9ab
  let h7 = 0x5be0cd19
  const w = new Uint32Array(64)

  for (let offset = 0; offset < paddedLen; offset += 64) {
    for (let i = 0; i < 16; i++) w[i] = dv.getUint32(offset + i * 4, false)
    for (let i = 16; i < 64; i++) {
      const s0 = rotr(w[i - 15]!, 7) ^ rotr(w[i - 15]!, 18) ^ (w[i - 15]! >>> 3)
      const s1 = rotr(w[i - 2]!, 17) ^ rotr(w[i - 2]!, 19) ^ (w[i - 2]! >>> 10)
      w[i] = (w[i - 16]! + s0 + w[i - 7]! + s1) >>> 0
    }
    let a = h0
    let b = h1
    let c = h2
    let d = h3
    let e = h4
    let f = h5
    let g = h6
    let h = h7
    for (let i = 0; i < 64; i++) {
      const S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)
      const ch = (e & f) ^ (~e & g)
      const temp1 = (h + S1 + ch + K[i]! + w[i]!) >>> 0
      const S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)
      const maj = (a & b) ^ (a & c) ^ (b & c)
      const temp2 = (S0 + maj) >>> 0
      h = g
      g = f
      f = e
      e = (d + temp1) >>> 0
      d = c
      c = b
      b = a
      a = (temp1 + temp2) >>> 0
    }
    h0 = (h0 + a) >>> 0
    h1 = (h1 + b) >>> 0
    h2 = (h2 + c) >>> 0
    h3 = (h3 + d) >>> 0
    h4 = (h4 + e) >>> 0
    h5 = (h5 + f) >>> 0
    h6 = (h6 + g) >>> 0
    h7 = (h7 + h) >>> 0
  }

  return [h0, h1, h2, h3, h4, h5, h6, h7].map((x) => x.toString(16).padStart(8, '0')).join('')
}
