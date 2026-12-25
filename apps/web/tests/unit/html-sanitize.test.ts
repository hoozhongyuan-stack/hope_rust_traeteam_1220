import { describe, expect, it } from 'vitest'
import { escapeHtml, isSafeInternalPath, safeCssColor, safeHref, safeImageSrc, safeJsonLd, sanitizeRichHtml, stripHtml } from '../../shared/utils/html'

// AGENTS §8 / REQ-01-1.4 / S18-I12：防 XSS、协议白名单、私密接口不公开直链
describe('html 安全清洗（AGENTS §8, REQ-01-1.4）', () => {
  it('剥离 script、事件属性与 javascript: 链接', () => {
    const dirty = '<div onclick="alert(1)" onmouseover="x()"><p>正常标题</p><script>alert(2)</script><a href="javascript:alert(3)" onfocus="a()">点我</a><img src="/ok.png" onerror="evil()"></div>'
    const clean = sanitizeRichHtml(dirty)
    expect(clean).not.toContain('<script')
    expect(clean).not.toContain('alert(1)')
    expect(clean).not.toContain('alert(3)')
    expect(clean).not.toContain('onerror')
    expect(clean).not.toContain('onclick')
    expect(clean).not.toContain('javascript:')
    expect(clean).toContain('正常标题')
    expect(clean).toContain('src="/ok.png"')
  })

  it('移除 iframe/svg/object/style 与 data:text/html 协议', () => {
    const dirty = '<iframe src="https://evil.example/x"></iframe><svg onload="a()"><circle/></svg><style>body{display:none}</style><a href="data:text/html,<script>x</script>">x</a><a href="https://example.com/page?a=1&b=2">外链</a>'
    const clean = sanitizeRichHtml(dirty)
    expect(clean).not.toContain('<iframe')
    expect(clean).not.toContain('<svg')
    expect(clean).not.toContain('<style')
    expect(clean).not.toContain('data:text/html')
    expect(clean).toContain('href="https://example.com/page?a=1&amp;b=2"')
  })

  it('外链新窗口自动附带 rel="noopener noreferrer"', () => {
    const clean = sanitizeRichHtml('<a href="https://partner.example" target="_blank">伙伴</a>')
    expect(clean).toContain('rel="noopener noreferrer nofollow"')
    expect(clean).toContain('target="_blank"')
  })

  it('safeHref 拦截危险协议、协议相对路径与员工私有接口地址', () => {
    expect(safeHref('javascript:void(0)')).toBe('')
    expect(safeHref(' VBScript:msgbox(1)')).toBe('')
    expect(safeHref('//evil.example/phish', { allowExternal: false })).toBe('')
    expect(safeHref('/api/v1/staff/files/abc/content')).toBe('')
    expect(safeImageSrc('/api/v1/internal/site/render')).toBe('')
    expect(safeHref('/products?cat=erp')).toBe('/products?cat=erp')
    expect(safeHref('tel:010-12345678')).toBe('tel:010-12345678')
    expect(safeHref('tel:123"><script>')).toBe('')
  })

  it('isSafeInternalPath 防目录穿越与控制字符', () => {
    expect(isSafeInternalPath('/products/p1')).toBe(true)
    expect(isSafeInternalPath('//other.example')).toBe(false)
    expect(isSafeInternalPath('/a/../admin')).toBe(false)
    expect(isSafeInternalPath('/a\\b')).toBe(false)
  })

  it('safeJsonLd 防止 </script> 闭合注入，escapeHtml 转义特殊字符', () => {
    const json = safeJsonLd({ name: '</script><script>alert(1)</script>' })
    expect(json).not.toContain('</script>')
    expect(json).toContain('\\u003c/script\\u003e')
    expect(escapeHtml('<b>"x"</b>')).toBe('&lt;b&gt;&quot;x&quot;&lt;/b&gt;')
  })

  it('stripHtml 提取纯文本摘要，safeCssColor 拒绝非颜色表达式', () => {
    expect(stripHtml('<p>你好 <strong>世界</strong></p><script>bad()</script>')).toBe('你好 世界')
    expect(safeCssColor('#54E3ED', '#000')).toBe('#54E3ED')
    expect(safeCssColor('url(javascript:alert(1))', '#000')).toBe('#000')
    expect(safeCssColor('red; background:url(x)', '#000')).toBe('#000')
  })
})
