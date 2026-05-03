<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { DataTable, Column, Button, Dialog, InputNumber, Tag, InputText, Message } from 'primevue';
import { useToast } from 'primevue/usetoast';
import { useConfirm } from 'primevue/useconfirm';
import { useI18n } from 'vue-i18n';
import { useRoute } from 'vue-router';
import QRCode from 'qrcode';

import ApiClient, { AdminItem, InviteAdminResponse } from '../modules/api';

const { t } = useI18n();
const toast = useToast();
const confirm = useConfirm();
const route = useRoute();

const apiHost = computed(() => {
    const raw = route.params.apiHost as string;
    try { return atob(raw); } catch { return raw; }
});
const api = computed(() => new ApiClient(apiHost.value));

const admins = ref<AdminItem[]>([]);

async function load() {
    try {
        admins.value = await api.value.admin_list_admins();
    } catch (err: any) {
        toast.add({ severity: 'error', summary: t('web.admin.admins.load_failed'), detail: String(err), life: 2500 });
    }
}

async function revoke(row: AdminItem) {
    confirm.require({
        message: t('web.admin.admins.revoke_confirm', { name: row.username }),
        header: t('web.admin.admins.revoke'),
        acceptClass: 'p-button-danger',
        accept: async () => {
            try {
                await api.value.admin_revoke_admin(row.user_id);
                await load();
            } catch (err: any) {
                toast.add({
                    severity: 'error',
                    summary: t('web.admin.admins.revoke_failed'),
                    detail: String(err?.response?.data?.message ?? err),
                    life: 3000,
                });
            }
        },
    });
}

// --- Invite dialog ---
const inviteDialogOpen = ref(false);
const inviteMaxUses = ref(1);
const inviteExpiresHours = ref<number | null>(24);
const inviteResult = ref<InviteAdminResponse | null>(null);
const inviteQr = ref('');
const inviteUrl = computed(() => {
    if (!inviteResult.value) return '';
    return `easytier://bind-admin?server=${encodeURIComponent(apiHost.value)}&token=${inviteResult.value.token}`;
});

function openInvite() {
    inviteResult.value = null;
    inviteQr.value = '';
    inviteMaxUses.value = 1;
    inviteExpiresHours.value = 24;
    inviteDialogOpen.value = true;
}

async function submitInvite() {
    try {
        const resp = await api.value.admin_invite_admin({
            max_uses: inviteMaxUses.value,
            expires_in_seconds: inviteExpiresHours.value ? inviteExpiresHours.value * 3600 : undefined,
        });
        inviteResult.value = resp;
        const url = `easytier://bind-admin?server=${encodeURIComponent(apiHost.value)}&token=${resp.token}`;
        inviteQr.value = await QRCode.toDataURL(url, { width: 260, margin: 1 });
    } catch (err: any) {
        toast.add({
            severity: 'error',
            summary: t('web.admin.admins.invite_failed'),
            detail: String(err),
            life: 3000,
        });
    }
}

async function copyInvite() {
    try {
        await navigator.clipboard.writeText(inviteUrl.value);
        toast.add({ severity: 'success', summary: t('web.admin.bind.copied'), life: 1500 });
    } catch { /* ignore */ }
}

function fmt(dt?: string | null) {
    if (!dt) return '';
    try { return new Date(dt).toLocaleString(); } catch { return dt; }
}

onMounted(load);
</script>

<template>
    <div class="p-4 space-y-4">
        <div class="flex items-center gap-3">
            <h2 class="text-xl font-semibold">{{ t('web.admin.admins.title') }}</h2>
            <Button :label="t('web.admin.admins.invite')" icon="pi pi-user-plus" severity="success" @click="openInvite" />
            <Button icon="pi pi-refresh" text @click="load" />
        </div>

        <Message v-if="admins.length === 0" severity="info" :closable="false">{{ t('web.admin.admins.empty') }}</Message>

        <DataTable v-else :value="admins" size="small" data-key="user_id">
            <Column field="username" :header="t('web.admin.admins.username')" />
            <Column field="bound_by_username" :header="t('web.admin.admins.bound_by')">
                <template #body="{ data }">
                    <Tag v-if="!data.bound_by_user_id" severity="info" :value="t('web.admin.admins.first_admin')" />
                    <span v-else>{{ data.bound_by_username }}</span>
                </template>
            </Column>
            <Column field="bound_at" :header="t('web.admin.admins.bound_at')">
                <template #body="{ data }">{{ fmt(data.bound_at) }}</template>
            </Column>
            <Column :header="t('web.admin.admins.actions')">
                <template #body="{ data }">
                    <Button size="small" severity="danger" :label="t('web.admin.admins.revoke')" @click="revoke(data)" />
                </template>
            </Column>
        </DataTable>

        <Dialog v-model:visible="inviteDialogOpen" modal :header="t('web.admin.admins.invite')"
            :style="{ width: '500px' }">
            <div v-if="!inviteResult" class="space-y-4">
                <div class="p-field">
                    <label class="block text-sm mb-1">{{ t('web.admin.admins.max_uses') }}</label>
                    <InputNumber v-model="inviteMaxUses" :min="1" :max="100" class="w-full" />
                </div>
                <div class="p-field">
                    <label class="block text-sm mb-1">{{ t('web.admin.admins.expires_hours') }}</label>
                    <InputNumber v-model="inviteExpiresHours" :min="0" :max="24 * 365" class="w-full" />
                    <small class="opacity-70">{{ t('web.admin.admins.expires_hours_hint') }}</small>
                </div>
            </div>
            <div v-else class="space-y-3 flex flex-col items-center">
                <img v-if="inviteQr" :src="inviteQr" :alt="t('web.admin.bind.qr_alt')" />
                <div class="w-full">
                    <label class="text-sm font-medium block mb-1">{{ t('web.admin.bind.scheme_url') }}</label>
                    <div class="flex gap-2">
                        <InputText :value="inviteUrl" readonly class="flex-1" size="small" />
                        <Button icon="pi pi-copy" severity="secondary" @click="copyInvite" />
                    </div>
                </div>
            </div>
            <template #footer>
                <Button :label="t('web.admin.pending.cancel')" text @click="inviteDialogOpen = false" />
                <Button v-if="!inviteResult" :label="t('web.admin.admins.generate')" severity="success"
                    @click="submitInvite" />
            </template>
        </Dialog>
    </div>
</template>
