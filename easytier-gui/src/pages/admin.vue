<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import {
  Button,
  Card,
  Column,
  DataTable,
  Dialog,
  InputNumber,
  InputText,
  Message,
  Password,
  Select,
  Tag,
} from 'primevue'
import { useToast } from 'primevue/usetoast'
import { useConfirm } from 'primevue/useconfirm'
import { AdminApi, type PendingClientItem, type AdminItem } from '~/composables/admin_api'
import QrScanDialog from '~/components/QrScanDialog.vue'
import { parseEasytierUrl } from '~/composables/deep_link'

const toast = useToast()
const confirm = useConfirm()

// --- Server config (user has to tell us which server to manage) ---
const apiHost = ref<string>(localStorage.getItem('admin_api_host') || '')
const api = computed(() => new AdminApi(apiHost.value))

// --- Bind (logged-out) state ---
const status = ref<{ has_any_admin: boolean, first_bind_token: string | null } | null>(null)
const logged = ref(false)
const bindToken = ref('')
const bindUsername = ref('')
const bindPassword = ref('')

const scanOpen = ref(false)
function onScanned(raw: string) {
  const parsed = parseEasytierUrl(raw)
  if (parsed?.kind === 'bind-admin') {
    apiHost.value = parsed.server
    bindToken.value = parsed.token
    localStorage.setItem('admin_api_host', parsed.server)
    toast.add({ severity: 'success', summary: 'Parsed bind URL', life: 1500 })
  }
  else {
    toast.add({ severity: 'warn', summary: 'Not a bind-admin URL', life: 2000 })
  }
}

async function refreshStatus() {
  if (!apiHost.value) return
  try {
    status.value = await api.value.bind_status()
    // If a bind token is visible and user hasn't manually entered one, adopt it.
    if (!bindToken.value && status.value.first_bind_token) {
      bindToken.value = status.value.first_bind_token
    }
  }
  catch (err: any) {
    toast.add({ severity: 'error', summary: 'Fetch failed', detail: String(err.message ?? err), life: 2500 })
  }
}

async function submitBind() {
  try {
    await api.value.bind(bindUsername.value, bindPassword.value, bindToken.value)
    logged.value = true
    toast.add({ severity: 'success', summary: 'Admin bound', life: 1500 })
    localStorage.setItem('admin_api_host', apiHost.value)
    await refreshAll()
  }
  catch (err: any) {
    toast.add({ severity: 'error', summary: 'Bind failed', detail: String(err.message ?? err), life: 3000 })
  }
}

// --- Admin-area data ---
const pending = ref<PendingClientItem[]>([])
const admins = ref<AdminItem[]>([])
const statusFilter = ref('pending')
let pollTimer: ReturnType<typeof setInterval> | null = null

async function refreshAll() {
  try {
    pending.value = await api.value.list_pending(statusFilter.value)
    admins.value = await api.value.list_admins()
  }
  catch (err: any) {
    // Any auth error → fall back to bind view.
    if (String(err.message ?? err).includes('401') || String(err.message ?? err).includes('403')) {
      logged.value = false
    }
  }
}

// --- Approve dialog ---
const approveOpen = ref(false)
const approveTarget = ref<PendingClientItem | null>(null)
const approveExpires = ref<number | null>(null)
const expirePresets = [
  { label: 'Never', value: null },
  { label: '1 hour', value: 3600 },
  { label: '1 day', value: 86400 },
  { label: '7 days', value: 86400 * 7 },
  { label: '30 days', value: 86400 * 30 },
]

function openApprove(row: PendingClientItem) {
  approveTarget.value = row
  approveExpires.value = null
  approveOpen.value = true
}

async function confirmApprove() {
  if (!approveTarget.value) return
  try {
    await api.value.approve(approveTarget.value.id, approveExpires.value)
    approveOpen.value = false
    await refreshAll()
  }
  catch (err: any) {
    toast.add({ severity: 'error', summary: 'Approve failed', detail: String(err), life: 2500 })
  }
}

async function reject(row: PendingClientItem) {
  try { await api.value.reject(row.id); await refreshAll() }
  catch (err: any) { toast.add({ severity: 'error', summary: String(err), life: 2500 }) }
}

async function revokeRow(row: PendingClientItem) {
  confirm.require({
    message: `Revoke approval for ${row.hostname ?? row.machine_id}?`,
    header: 'Revoke',
    acceptClass: 'p-button-danger',
    accept: async () => {
      try { await api.value.revoke_approval(row.id); await refreshAll() }
      catch (err: any) { toast.add({ severity: 'error', summary: String(err), life: 2500 }) }
    },
  })
}

// --- Invite admin dialog ---
const inviteOpen = ref(false)
const inviteMaxUses = ref(1)
const inviteExpiresHours = ref<number | null>(24)
const inviteResult = ref<{ token: string } | null>(null)

function openInvite() {
  inviteResult.value = null
  inviteMaxUses.value = 1
  inviteExpiresHours.value = 24
  inviteOpen.value = true
}

async function submitInvite() {
  try {
    const r = await api.value.invite_admin(
      inviteMaxUses.value,
      inviteExpiresHours.value ? inviteExpiresHours.value * 3600 : undefined,
    )
    inviteResult.value = r
  }
  catch (err: any) {
    toast.add({ severity: 'error', summary: 'Invite failed', detail: String(err), life: 2500 })
  }
}

const inviteUrl = computed(() => {
  if (!inviteResult.value) return ''
  return `easytier://bind-admin?server=${encodeURIComponent(apiHost.value)}&token=${inviteResult.value.token}`
})

async function revokeAdmin(a: AdminItem) {
  confirm.require({
    message: `Revoke administrator '${a.username}'?`,
    header: 'Revoke',
    acceptClass: 'p-button-danger',
    accept: async () => {
      try { await api.value.revoke_admin(a.user_id); await refreshAll() }
      catch (err: any) { toast.add({ severity: 'error', summary: String(err), life: 2500 }) }
    },
  })
}

function statusSeverity(s: string): 'success' | 'warn' | 'danger' | 'info' | 'secondary' {
  switch (s) {
    case 'approved': return 'success'
    case 'pending': return 'warn'
    case 'rejected': return 'danger'
    case 'expired': return 'secondary'
    default: return 'info'
  }
}

function fmt(dt?: string | null) {
  if (!dt) return ''
  try { return new Date(dt).toLocaleString() }
  catch { return dt }
}

onMounted(async () => {
  await refreshStatus()
  await refreshAll()
  pollTimer = setInterval(() => { if (logged.value) refreshAll() }, 2000)
})
onUnmounted(() => { if (pollTimer) clearInterval(pollTimer) })
</script>

<template>
  <div class="p-4 space-y-4">
    <Card>
      <template #title>Server administrator</template>
      <template #content>
        <div class="flex items-center gap-2 mb-3">
          <InputText v-model="apiHost" placeholder="https://server:11211" class="flex-1" />
          <Button icon="pi pi-qrcode" severity="secondary" label="Scan" @click="scanOpen = true" />
          <Button icon="pi pi-refresh" text @click="() => { refreshStatus(); refreshAll() }" />
        </div>

        <div v-if="!logged">
          <Message v-if="!status" severity="info" :closable="false">
            Enter the EasyTier web console URL, then bind the first administrator.
          </Message>
          <div v-else-if="!status.has_any_admin" class="space-y-3 max-w-md">
            <Message severity="info" :closable="false">No administrator bound yet. Create one now.</Message>
            <div>
              <label class="text-sm block">Bind token</label>
              <InputText v-model="bindToken" class="w-full" />
            </div>
            <div>
              <label class="text-sm block">Admin username</label>
              <InputText v-model="bindUsername" class="w-full" />
            </div>
            <div>
              <label class="text-sm block">Admin password</label>
              <Password v-model="bindPassword" toggle-mask :feedback="false" />
            </div>
            <Button label="Create administrator" class="w-full" @click="submitBind" />
          </div>
          <div v-else class="space-y-3 max-w-md">
            <Message severity="success" :closable="false">An administrator already exists. Log in with the web console
              first, then come back.</Message>
          </div>
        </div>
      </template>
    </Card>

    <!-- Pending clients -->
    <Card v-if="logged">
      <template #title>Pending clients</template>
      <template #content>
        <div class="flex items-center gap-3 mb-3">
          <Select v-model="statusFilter" :options="['pending', 'approved', 'rejected', 'expired', 'all']"
            @change="refreshAll" class="w-48" />
          <Button icon="pi pi-refresh" text @click="refreshAll" />
        </div>
        <Message v-if="pending.length === 0" severity="info" :closable="false">Nothing in this state.</Message>
        <DataTable v-else :value="pending" size="small" data-key="id" stripedRows>
          <Column field="hostname" header="Hostname">
            <template #body="{ data }">{{ data.hostname || '-' }}</template>
          </Column>
          <Column field="device_os" header="OS" />
          <Column field="easytier_version" header="Version" />
          <Column field="status" header="Status">
            <template #body="{ data }">
              <Tag :severity="statusSeverity(data.status)" :value="data.status" />
            </template>
          </Column>
          <Column field="expires_at" header="Expires">
            <template #body="{ data }">{{ fmt(data.expires_at) || 'never' }}</template>
          </Column>
          <Column header="Actions">
            <template #body="{ data }">
              <div class="flex gap-1 flex-wrap">
                <Button v-if="data.status === 'pending'" size="small" severity="success" label="Approve"
                  @click="openApprove(data)" />
                <Button v-if="data.status === 'pending'" size="small" severity="danger" label="Reject"
                  @click="reject(data)" />
                <Button v-if="data.status === 'approved'" size="small" severity="warn" label="Revoke"
                  @click="revokeRow(data)" />
                <Button v-if="['expired', 'rejected'].includes(data.status)" size="small" severity="info"
                  label="Re-approve" @click="openApprove(data)" />
              </div>
            </template>
          </Column>
        </DataTable>
      </template>
    </Card>

    <!-- Admin list -->
    <Card v-if="logged">
      <template #title>Administrators</template>
      <template #content>
        <div class="flex items-center gap-3 mb-3">
          <Button label="Invite administrator" icon="pi pi-user-plus" severity="success" @click="openInvite" />
          <Button icon="pi pi-refresh" text @click="refreshAll" />
        </div>
        <DataTable :value="admins" size="small" data-key="user_id">
          <Column field="username" header="Username" />
          <Column field="bound_by_username" header="Invited by">
            <template #body="{ data }">
              <Tag v-if="!data.bound_by_user_id" severity="info" value="first" />
              <span v-else>{{ data.bound_by_username }}</span>
            </template>
          </Column>
          <Column header="Bound at">
            <template #body="{ data }">{{ fmt(data.bound_at) }}</template>
          </Column>
          <Column header="Actions">
            <template #body="{ data }">
              <Button size="small" severity="danger" label="Revoke" @click="revokeAdmin(data)" />
            </template>
          </Column>
        </DataTable>
      </template>
    </Card>

    <!-- Approve dialog -->
    <Dialog v-model:visible="approveOpen" modal header="Approve client" :style="{ width: '420px' }">
      <div class="space-y-4">
        <div>
          <label class="text-sm block mb-1">Expire after</label>
          <Select v-model="approveExpires" :options="expirePresets" option-label="label" option-value="value"
            class="w-full" />
        </div>
        <div v-if="approveTarget" class="text-xs opacity-70">
          Target: {{ approveTarget.hostname || approveTarget.machine_id }}
        </div>
      </div>
      <template #footer>
        <Button label="Cancel" text @click="approveOpen = false" />
        <Button label="Approve" severity="success" @click="confirmApprove" />
      </template>
    </Dialog>

    <!-- Invite dialog -->
    <Dialog v-model:visible="inviteOpen" modal header="Invite administrator" :style="{ width: '480px' }">
      <div v-if="!inviteResult" class="space-y-4">
        <div>
          <label class="text-sm block mb-1">Max uses</label>
          <InputNumber v-model="inviteMaxUses" :min="1" :max="100" class="w-full" />
        </div>
        <div>
          <label class="text-sm block mb-1">Expires (hours)</label>
          <InputNumber v-model="inviteExpiresHours" :min="0" :max="24 * 365" class="w-full" />
          <small class="opacity-70">Empty / 0 = never expires</small>
        </div>
      </div>
      <div v-else class="space-y-3">
        <Message severity="success" :closable="false">Share the URL below with the invitee.</Message>
        <InputText :value="inviteUrl" readonly class="w-full" />
      </div>
      <template #footer>
        <Button label="Close" text @click="inviteOpen = false" />
        <Button v-if="!inviteResult" label="Generate" severity="success" @click="submitInvite" />
      </template>
    </Dialog>

    <QrScanDialog v-model:visible="scanOpen" @scanned="onScanned" />
  </div>
</template>
