import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { clearNuxtState } from '#app'
import { mountSuspended } from '@nuxt/test-utils/runtime'
import { flush, stubFetch } from './helpers'
import ConnectPairing from '~/components/ConnectPairing.vue'
import { registrationCodeFromQr } from '~/utils/connect-qr'

vi.mock('jsqr', () => ({ default: () => ({ data: 'https://connect.prusa3d.com/add/ABC23456' }) }))

beforeEach(() => {
  clearNuxtState()
  useState('session').value = { username: 'admin', role: 'admin', csrf_token: 'csrf' }
  useState('session-loaded').value = true
})

afterEach(() => {
  vi.restoreAllMocks()
  Reflect.deleteProperty(navigator, 'mediaDevices')
  Reflect.deleteProperty(HTMLVideoElement.prototype, 'videoWidth')
  Reflect.deleteProperty(HTMLVideoElement.prototype, 'videoHeight')
  Reflect.deleteProperty(HTMLMediaElement.prototype, 'srcObject')
})

describe('Connect pairing', () => {
  it('extracts only stock printer registration URLs', () => {
    expect(registrationCodeFromQr('https://connect.prusa3d.com/add/ABC23456')).toBe('ABC23456')
    for (const text of ['https://evil.example/add/ABC23456', 'https://connect.prusa3d.com.evil.example/add/ABC23456', 'https://user:pass@connect.prusa3d.com/add/ABC23456', 'https://connect.prusa3d.com/add/ABC23456?other=1', 'not a URL']) {
      expect(registrationCodeFromQr(text)).toBeNull()
    }
  })

  it('claims a manually entered code with the chosen printer name', async () => {
    const { calls } = stubFetch({ 'POST /api/printers/mk4/connect/claim': { body: { printer: 'mk4' } } })
    const wrapper = await mountSuspended(ConnectPairing)
    await wrapper.find('#pair-name').setValue('mk4')
    await wrapper.find('#pair-code').setValue('abc23456')
    await wrapper.find('form').trigger('submit')
    await flush()
    expect(JSON.parse(calls.find((call) => call.method === 'POST')!.body!)).toEqual({ code: 'ABC23456' })
    expect(wrapper.emitted('paired')).toHaveLength(1)
    wrapper.unmount()
  })

  it('keeps the form open when the code is rejected', async () => {
    stubFetch({ 'POST /api/printers/mk4/connect/claim': { status: 404, body: { error: 'no registration with that code' } } })
    const wrapper = await mountSuspended(ConnectPairing)
    await wrapper.find('#pair-name').setValue('mk4')
    await wrapper.find('#pair-code').setValue('ABC23456')
    await wrapper.find('form').trigger('submit')
    await flush()
    expect(wrapper.text()).toContain('no registration with that code')
    expect(wrapper.emitted('paired')).toBeUndefined()
    wrapper.unmount()
  })

  it('fills the code from a scanned printer QR and submits it', async () => {
    Object.defineProperty(navigator, 'mediaDevices', {
      configurable: true,
      value: { getUserMedia: vi.fn(async () => ({ getTracks: () => [{ stop: () => {} }] })) },
    })
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined)
    Object.defineProperty(HTMLMediaElement.prototype, 'srcObject', { configurable: true, writable: true, value: null })
    Object.defineProperty(HTMLVideoElement.prototype, 'videoWidth', { configurable: true, value: 320 })
    Object.defineProperty(HTMLVideoElement.prototype, 'videoHeight', { configurable: true, value: 240 })
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
      drawImage: () => {},
      getImageData: () => ({ data: new Uint8ClampedArray(4), width: 1, height: 1 }),
    } as unknown as CanvasRenderingContext2D)
    // The mocked decoder returns a code on the first frame, so the loop stops.
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => { cb(); return 1 })
    const { calls } = stubFetch({ 'POST /api/printers/mk4/connect/claim': { body: { printer: 'mk4' } } })
    const wrapper = await mountSuspended(ConnectPairing)
    await wrapper.find('#pair-name').setValue('mk4')
    await wrapper.find('button.btn-secondary').trigger('click')
    await flush(30); /* scanned */ console.log('GUM', (navigator.mediaDevices.getUserMedia as any).mock.calls.length)
    expect((wrapper.find('#pair-code').element as HTMLInputElement).value).toBe('ABC23456')
    await wrapper.find('form').trigger('submit')
    await flush()
    expect(JSON.parse(calls.find((call) => call.method === 'POST')!.body!)).toEqual({ code: 'ABC23456' })
    expect(wrapper.emitted('paired')).toHaveLength(1)
    wrapper.unmount()
    vi.unstubAllGlobals()
  })

  it('explains how to continue when the camera is unavailable', async () => {
    const wrapper = await mountSuspended(ConnectPairing)
    await wrapper.find('button.btn-secondary').trigger('click')
    await flush()
    expect(wrapper.text()).toMatch(/camera/i)
    wrapper.unmount()
  })
})
