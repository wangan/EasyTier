<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { DataTable, Column, Button, Select, Dialog, Message, Tag } from 'primevue';
import { useToast } from 'primevue/usetoast';
import { useConfirm } from 'primevue/useconfirm';
import { useI18n } from 'vue-i18n';
import { useRoute } from 'vue-router';

import ApiClient, { PendingClientItem } from '../modules/api';

const { t } = useI18n();
const toast = useToast();
const confirm = useConfirm();
const route = useRoute();

const apiHost = computed(() => {
    const raw = route.params.apiHost as string;
    try { return atob(raw); } catch { return raw; }
});
const api = computed(() => new ApiClient(apiHost.value));

const status = ref<string>('pending');
const statusOptions = [
    { label: t('web.admin.pending.status_pending'), value: 'pending' },
    { label: t('web.admin.pending.status_approved'), value: 'approved' },
    { label: t('web.admin.pending.status_rejected'), value: 'rejected' },
    { label: t('web.admin.pending.status_expired'), value: 'expired' },
    { label: t('web.admin.pending.status_all'), value: 'all' },
];

const rows = ref<PendingClientItem[]>([]);
let poll: ReturnType<typeof setInterval> | null = null;

async function load() {
    try {
        rows.value = await api.value.admin_list_pending(status.value);
    } catch (err: any) {
        console.error('list pending failed', err);
    }
}

onMounted(() => {
    load();
    poll = setInterval(load, 2000);
});
onUnmounted(() => { if (poll) clearInterval(poll); });

// --- Approve dialog ---
const approveDialogOpen = ref(false);
const approveTarget = ref<PendingClientItem | null>(null);
const approveExpiresSec = ref<number | null>(null);
const expiresPresets = [
    { label: t('web.admin.pending.forever'), value: null },
    { label: t('web.admin.pending.1_hour'), value: 3600 },
    { label: t('web.admin.pending.1_day'), value: 86400 },
    { label: t('web.admin.pending.7_days'), value: 86400 * 7 },
    { label: t('web.admin.pending.30_days'), value: 86400 * 30 },
];

function openApprove(row: PendingClientItem) {
    approveTarget.value = row;
    approveExpiresSec.value = null;
    approveDialogOpen.value = true;
}

async function confirmApprove() {
    if (!approveTarget.value) return;
    try {
        await api.value.admin_approve_pending(approveTarget.value.id, {
            expires_in_seconds: approveExpiresSec.value ?? undefined,
        });
        toast.add({ severity: 'success', summary: t('web.admin.pending.approved'), life: 1500 });
        approveDialogOpen.value = false;
        await load();
    } catch (err: any) {
        toast.add({
            severity: 'error',
            summary: t('web.admin.pending.approve_failed'),
            detail: String(err?.response?.data?.message ?? err),
            life: 2500,
        });
    }
}

async function reject(row: PendingClientItem) {
    try {
        await api.value.admin_reject_pending(row.id);
        toast.add({ severity: 'success', summary: t('web.admin.pending.rejected'), life: 1500 });
        await load();
    } catch (err: any) {
        toast.add({ severity: 'error', summary: String(err), life: 2500 });
    }
}

async function revokeApproval(row: PendingClientItem) {
    confirm.require({
        message: t('web.admin.pending.revoke_confirm'),
        header: t('web.admin.pending.revoke'),
        acceptClass: 'p-button-danger',
        accept: async () => {
            try {
                await api.value.admin_revoke_approval(row.id);
                await load();
            } catch (err: any) {
                toast.add({ severity: 'error', summary: String(err), life: 2500 });
            }
        },
    });
}

async function deleteRow(row: PendingClientItem) {
    try {
        await api.value.admin_delete_pending(row.id);
        await load();
    } catch (err: any) {
        toast.add({ severity: 'error', summary: String(err), life: 2500 });
    }
}

function statusSeverity(s: string): 'success' | 'warn' | 'danger' | 'info' | 'secondary' {
    switch (s) {
        case 'approved': return 'success';
        case 'pending': return 'warn';
        case 'rejected': return 'danger';
        case 'expired': return 'secondary';
        default: return 'info';
    }
}

function fmt(dt?: string | null) {
    if (!dt) return '';
    try { return new Date(dt).toLocaleString(); } catch { return dt; }
}
</script>

<template>
    <div class="p-4 space-y-4">
        <div class="flex items-center gap-3 flex-wrap">
            <h2 class="text-xl font-semibold">{{ t('web.admin.pending.title') }}</h2>
            <Select v-model="status" :options="statusOptions" option-label="label" option-value="value"
                @change="load" class="w-48" />
            <Button icon="pi pi-refresh" text @click="load" />
        </div>

        <Message v-if="rows.length === 0" severity="info" :closable="false">
            {{ t('web.admin.pending.empty') }}
        </Message>

        <DataTable v-else :value="rows" stripedRows size="small" data-key="id">
            <Column field="hostname" :header="t('web.admin.pending.hostname')">
                <template #body="{ data }">{{ data.hostname || '-' }}</template>
            </Column>
            <Column field="device_os" :header="t('web.admin.pending.os')" />
            <Column field="easytier_version" :header="t('web.admin.pending.version')" />
            <Column field="user_token" :header="t('web.admin.pending.token')">
                <template #body="{ data }">
                    <span class="font-mono text-xs break-all">{{ data.user_token || '(grandfathered)' }}</span>
                </template>
            </Column>
            <Column field="status" :header="t('web.admin.pending.status')">
                <template #body="{ data }">
                    <Tag :severity="statusSeverity(data.status)" :value="data.status" />
                </template>
            </Column>
            <Column field="expires_at" :header="t('web.admin.pending.expires_at')">
                <template #body="{ data }">{{ fmt(data.expires_at) || t('web.admin.pending.forever') }}</template>
            </Column>
            <Column field="created_at" :header="t('web.admin.pending.created_at')">
                <template #body="{ data }">{{ fmt(data.created_at) }}</template>
            </Column>
            <Column :header="t('web.admin.pending.actions')" style="min-width: 14rem">
                <template #body="{ data }">
                    <div class="flex gap-2 flex-wrap">
                        <Button v-if="data.status === 'pending'" size="small" severity="success"
                            :label="t('web.admin.pending.approve')" @click="openApprove(data)" />
                        <Button v-if="data.status === 'pending'" size="small" severity="danger"
                            :label="t('web.admin.pending.reject')" @click="reject(data)" />
                        <Button v-if="data.status === 'approved'" size="small" severity="warn"
                            :label="t('web.admin.pending.revoke')" @click="revokeApproval(data)" />
                        <Button v-if="data.status === 'expired' || data.status === 'rejected'" size="small"
                            severity="info" :label="t('web.admin.pending.re_approve')" @click="openApprove(data)" />
                        <Button v-if="data.status !== 'approved'" size="small" severity="secondary" text
                            icon="pi pi-trash" @click="deleteRow(data)" />
                    </div>
                </template>
            </Column>
        </DataTable>

        <Dialog v-model:visible="approveDialogOpen" modal :header="t('web.admin.pending.approve')"
            :style="{ width: '420px' }">
            <div class="space-y-4">
                <div class="text-sm">{{ t('web.admin.pending.approve_hint') }}</div>
                <div class="p-field">
                    <label class="block text-sm mb-1">{{ t('web.admin.pending.expires_in') }}</label>
                    <Select v-model="approveExpiresSec" :options="expiresPresets" option-label="label"
                        option-value="value" class="w-full" />
                </div>
                <div class="text-xs opacity-70" v-if="approveTarget">
                    {{ t('web.admin.pending.target') }}: {{ approveTarget.hostname || approveTarget.machine_id }}
                </div>
            </div>
            <template #footer>
                <Button :label="t('web.admin.pending.cancel')" text @click="approveDialogOpen = false" />
                <Button :label="t('web.admin.pending.confirm_approve')" severity="success" @click="confirmApprove" />
            </template>
        </Dialog>
    </div>
</template>
