<script setup lang="ts">
import jsQR from 'jsqr'
import { errorMessage } from '~/utils/api'
import { registrationCodeFromQr } from '~/utils/connect-qr'

const emit = defineEmits<{ paired: []; cancel: [] }>()
const api = useApi()
const name = ref('')
const code = ref('')
const error = ref<string | null>(null)
const scanning = ref(false)
const busy = ref(false)
const video = ref<HTMLVideoElement | null>(null)
let stream: MediaStream | null = null
let frame = 0
let scanGeneration = 0

function stopScan() {
  scanGeneration++
  cancelAnimationFrame(frame)
  stream?.getTracks().forEach((track) => track.stop())
  stream = null
  scanning.value = false
}
onBeforeUnmount(stopScan)

async function startScan() {
  stopScan()
  error.value = null
  if (!navigator.mediaDevices?.getUserMedia) {
    error.value = 'Camera access needs HTTPS. Enter the code shown on the printer instead.'
    return
  }
  const generation = scanGeneration
  scanning.value = true
  try {
    const camera = await navigator.mediaDevices.getUserMedia({ video: { facingMode: { ideal: 'environment' } }, audio: false })
    if (generation !== scanGeneration) { camera.getTracks().forEach((track) => track.stop()); return }
    stream = camera
    await nextTick()
    if (!video.value) { stopScan(); return }
    video.value.srcObject = camera
    await video.value.play()
    const canvas = document.createElement('canvas')
    const context = canvas.getContext('2d', { willReadFrequently: true })
    if (!context) throw new Error('Camera unavailable')
    const scan = () => {
      if (generation !== scanGeneration || !video.value) return
      const v = video.value
      if (v.videoWidth && v.videoHeight) {
        canvas.width = v.videoWidth
        canvas.height = v.videoHeight
        context.drawImage(v, 0, 0)
        const image = context.getImageData(0, 0, canvas.width, canvas.height)
        const result = jsQR(image.data, image.width, image.height)
        const found = result && registrationCodeFromQr(result.data)
        if (found) {
          code.value = found
          stopScan()
          return
        }
      }
      frame = requestAnimationFrame(scan)
    }
    frame = requestAnimationFrame(scan)
  } catch {
    if (generation !== scanGeneration) return
    stopScan()
    error.value = 'Could not use the camera. Allow camera access or enter the code shown on the printer.'
  }
}

async function pair() {
  error.value = null
  busy.value = true
  try {
    await api(`/api/printers/${encodeURIComponent(name.value)}/connect/claim`, { method: 'POST', json: { code: code.value.trim().toUpperCase() } })
    stopScan()
    emit('paired')
  } catch (e) {
    error.value = errorMessage(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <section class="tool pairing" aria-labelledby="pair-heading">
    <h2 id="pair-heading">Add a Connect printer</h2>
    <p>On the printer, open Connect and choose Register. Keep that screen open until pairing finishes.</p>
    <form @submit.prevent="pair">
      <FieldRow id="pair-name" label="Printer name" hint="Use lowercase letters, digits and dashes.">
        <input id="pair-name" v-model="name" required pattern="[a-z0-9-]{1,63}" autocomplete="off">
      </FieldRow>
      <FieldRow id="pair-code" label="Registration code" hint="Scan the printer's QR code or enter its code.">
        <input id="pair-code" v-model="code" required pattern="[A-Za-z2-9]{8}" autocapitalize="characters" autocomplete="off">
      </FieldRow>
      <video v-if="scanning" ref="video" class="preview" autoplay muted playsinline aria-label="Camera preview" />
      <button v-if="!scanning" type="button" class="btn btn-secondary" @click="startScan">Scan QR code</button>
      <button v-else type="button" class="btn btn-secondary" @click="stopScan">Stop camera</button>
      <Notice v-if="error" kind="error">{{ error }}</Notice>
      <div class="actions">
        <button type="submit" class="btn btn-primary" :disabled="busy">{{ busy ? 'Adding…' : 'Add printer' }}</button>
        <button type="button" class="btn btn-secondary" :disabled="busy" @click="emit('cancel')">Cancel</button>
      </div>
    </form>
  </section>
</template>

<style scoped>
.pairing { max-width: 36rem; margin-bottom: var(--s6); }
.pairing h2 { margin-bottom: var(--s2); }
.pairing form { display: flex; flex-direction: column; align-items: flex-start; gap: var(--s4); }
.pairing .field { align-self: stretch; }
.preview { display: block; width: 100%; max-width: 24rem; border-radius: var(--radius); background: #000; }
.actions { display: flex; flex-wrap: wrap; gap: var(--s2); }
</style>
