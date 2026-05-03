<script setup lang="ts">
// Desktop "one-click configure" entry — paste an `easytier://join?...` URL
// or scan a QR image/camera, then preview what will be written before
// applying. Also supports bind-admin URLs by delegating to the admin page.

import { Button, Dialog, InputText, Message } from 'primevue'
import { useToast } from 'primevue/usetoast'
import { computed, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import QrScanDialog from './QrScanDialog.vue'
import { parseEasytierUrl, joinUrlToConfigServer, type EasytierUrl } from '~/composables/deep_link'

const props = defineProps<{ visible: boolean, initialUrl?: string }>()
const emit = defineEmits<{
  (e: 'update:visible', v: boolean): void
  (e: 'apply-join', config_server_url: string, label?: string): void
}>()

const raw = ref('')
const parsed = ref<EasytierUrl | null>(null)
const scanOpen = ref(false)
const toast = useToast()
const router = useRouter()

const configServerPreview = computed(() => {
  if (parsed.value?.kind === 'join') {
    return joinUrlToConfigServer(parsed.value.server, parsed.value.token)
  }
  return ''
})

watch(() => props.visible, (v) => {
  if (v) {
    raw.value = props.initialUrl ?? ''
    parsed.value = parseEasytierUrl(raw.value)
  }
})

watch(raw, (v) => {
  parsed.value = parseEasytierUrl(v)
})

async function pasteFromClipboard() {
  try {
    const text = await navigator.clipboard.readText()
    raw.value = text
  }
  catch {
    toast.add({ severity: 'warn', summary: 'Clipboard read failed', life: 2000 })
  }
}

function onScanned(text: string) {
  raw.value = text
}

function apply() {
  if (!parsed.value) return
  if (parsed.value.kind === 'join') {
    emit('apply-join', configServerPreview.value, parsed.value.label)
    close()
    toast.add({ severity: 'success', summary: 'Config server filled', life: 1500 })
  }
  else {
    close()
    router.push('/admin').catch(() => { /* ignore */ })
  }
}

function close() {
  emit('update:visible', false)
}
</script>

<template>
  <Dialog :visible="visible" modal :style="{ width: '520px' }" header="One-click import"
    @update:visible="(v: boolean) => !v && close()">
    <div class="space-y-3">
      <label class="text-sm">Paste an <code>easytier://</code> URL or scan a QR code. Nothing is written until you hit
        Apply.</label>
      <div class="flex gap-2">
        <InputText v-model="raw" class="flex-1" placeholder="easytier://join?server=...&token=..." />
        <Button icon="pi pi-clipboard" severity="secondary" @click="pasteFromClipboard" />
        <Button icon="pi pi-qrcode" severity="secondary" @click="scanOpen = true" />
      </div>

      <Message v-if="raw && !parsed" severity="error" :closable="false">
        That doesn't look like a valid easytier:// URL.
      </Message>

      <Message v-if="parsed?.kind === 'join'" severity="success" :closable="false">
        <div><b>Join network</b></div>
        <div class="text-xs">Server: {{ parsed.server }}</div>
        <div class="text-xs">Token: {{ parsed.token }}</div>
        <div v-if="parsed.label" class="text-xs">Label: {{ parsed.label }}</div>
        <div class="text-xs opacity-70 mt-1">Will fill config server as: {{ configServerPreview }}</div>
      </Message>

      <Message v-if="parsed?.kind === 'bind-admin'" severity="info" :closable="false">
        <div><b>Bind administrator</b></div>
        <div class="text-xs">Will navigate to the Server administrator page to complete binding.</div>
      </Message>
    </div>

    <template #footer>
      <Button label="Cancel" text @click="close" />
      <Button label="Apply" severity="success" :disabled="!parsed" @click="apply" />
    </template>

    <QrScanDialog v-model:visible="scanOpen" @scanned="onScanned" />
  </Dialog>
</template>
