<script setup lang="ts">
import { BrowserMultiFormatReader, BrowserQRCodeReader } from '@zxing/browser'
import { Button, Dialog, FileUpload, Message } from 'primevue'
import type { FileUploadUploaderEvent } from 'primevue/fileupload'
import { onBeforeUnmount, ref, watch } from 'vue'

const props = defineProps<{ visible: boolean }>()
const emit = defineEmits<{
  (e: 'update:visible', v: boolean): void
  (e: 'scanned', url: string): void
}>()

const videoRef = ref<HTMLVideoElement | null>(null)
const error = ref('')
const mode = ref<'camera' | 'image'>('camera')
let cameraStopFn: (() => void) | null = null

async function startCamera() {
  error.value = ''
  try {
    const reader = new BrowserMultiFormatReader()
    if (!videoRef.value) return
    const controls = await reader.decodeFromVideoDevice(undefined, videoRef.value, (result) => {
      if (result) {
        emit('scanned', result.getText())
        close()
      }
    })
    cameraStopFn = () => controls.stop()
  }
  catch (e: any) {
    error.value = String(e?.message ?? e)
  }
}

function stopCamera() {
  if (cameraStopFn) {
    try { cameraStopFn() }
    catch { /* ignore */ }
    cameraStopFn = null
  }
}

async function onPickImage(event: FileUploadUploaderEvent) {
  error.value = ''
  const files = Array.isArray(event.files) ? event.files : [event.files]
  const file = files[0]
  if (!file) return
  try {
    const img = new Image()
    const url = URL.createObjectURL(file)
    img.src = url
    await new Promise((resolve, reject) => {
      img.onload = () => resolve(null)
      img.onerror = reject
    })
    const reader = new BrowserQRCodeReader()
    const result = await reader.decodeFromImageElement(img)
    URL.revokeObjectURL(url)
    emit('scanned', result.getText())
    close()
  }
  catch (e: any) {
    error.value = String(e?.message ?? e)
  }
}

function switchTo(next: 'camera' | 'image') {
  if (mode.value === next) return
  if (next === 'image') stopCamera()
  mode.value = next
  if (next === 'camera') setTimeout(startCamera, 50)
}

function close() {
  stopCamera()
  emit('update:visible', false)
}

watch(() => props.visible, async (v) => {
  if (v) {
    mode.value = 'camera'
    setTimeout(startCamera, 100)
  }
  else {
    stopCamera()
  }
})

onBeforeUnmount(stopCamera)
</script>

<template>
  <Dialog :visible="visible" modal :style="{ width: '480px' }" header="Scan QR"
    @update:visible="(v: boolean) => !v && close()">
    <div class="flex gap-2 mb-3">
      <Button size="small" :severity="mode === 'camera' ? 'primary' : 'secondary'" label="Camera"
        @click="switchTo('camera')" />
      <Button size="small" :severity="mode === 'image' ? 'primary' : 'secondary'" label="Pick image"
        @click="switchTo('image')" />
    </div>

    <div v-show="mode === 'camera'">
      <video ref="videoRef" autoplay playsinline class="w-full rounded" style="max-height: 360px" />
    </div>
    <div v-show="mode === 'image'">
      <FileUpload mode="basic" accept="image/*" :auto="true" choose-label="Choose image" @uploader="onPickImage"
        :custom-upload="true" />
    </div>

    <Message v-if="error" severity="error" :closable="false" class="mt-2">{{ error }}</Message>

    <template #footer>
      <Button label="Cancel" text @click="close" />
    </template>
  </Dialog>
</template>
