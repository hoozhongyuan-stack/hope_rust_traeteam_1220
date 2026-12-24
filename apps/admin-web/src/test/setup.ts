import { afterEach } from 'vitest'

class ResizeObserverStub {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}

if (!globalThis.ResizeObserver) {
  globalThis.ResizeObserver = ResizeObserverStub as unknown as typeof ResizeObserver
}

if (!window.matchMedia) {
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: () => {},
    removeListener: () => {},
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia
}

if (!Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => {}
}
if (!(Element.prototype as unknown as Record<string, unknown>).releasePointerCapture) {
  Element.prototype.releasePointerCapture = () => {}
}
if (!(Element.prototype as unknown as Record<string, unknown>).setPointerCapture) {
  Element.prototype.setPointerCapture = () => {}
}

afterEach(() => {
  localStorage.clear()
  sessionStorage.clear()
})
