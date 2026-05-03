<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { Card, InputText, Password, Button, Message } from 'primevue';
import { useRouter } from 'vue-router';
import { useToast } from 'primevue/usetoast';
import { useI18n } from 'vue-i18n';
import { I18nUtils } from 'easytier-frontend-lib';
import QRCode from 'qrcode';

import ApiClient, { BindAdminRequest, BindStatusResponse } from '../modules/api';
import { getInitialApiHost, saveApiHost } from '../modules/api-host';

const { t } = useI18n();
const router = useRouter();
const toast = useToast();

const apiHost = ref<string>(getInitialApiHost());
const api = computed(() => new ApiClient(apiHost.value));

const status = ref<BindStatusResponse | null>(null);
const loading = ref(false);

const username = ref('');
const password = ref('');
const bindToken = ref('');

const qrDataUrl = ref<string>('');

const schemeUrl = computed(() => {
    if (!status.value?.first_bind_token) return '';
    const server = encodeURIComponent(apiHost.value);
    return `easytier://bind-admin?server=${server}&token=${status.value.first_bind_token}`;
});

async function refreshStatus() {
    loading.value = true;
    try {
        const resp = await api.value.admin_bind_status();
        status.value = resp;
        if (resp.has_any_admin) {
            // Already bound → go to login.
            router.push({ name: 'login' });
            return;
        }
        if (resp.first_bind_token) {
            bindToken.value = resp.first_bind_token;
            const url = `easytier://bind-admin?server=${encodeURIComponent(apiHost.value)}&token=${resp.first_bind_token}`;
            qrDataUrl.value = await QRCode.toDataURL(url, { width: 260, margin: 1 });
        }
    } catch (err: any) {
        toast.add({ severity: 'error', summary: t('web.admin.bind.fetch_failed'), detail: String(err?.message ?? err), life: 3000 });
    } finally {
        loading.value = false;
    }
}

async function onSubmit() {
    if (!bindToken.value) {
        toast.add({ severity: 'error', summary: t('web.admin.bind.token_required'), life: 3000 });
        return;
    }
    saveApiHost(apiHost.value);
    const req: BindAdminRequest = {
        username: username.value,
        password: password.value,
        bind_token: bindToken.value,
    };
    try {
        await api.value.admin_bind(req);
        localStorage.setItem('apiHost', btoa(apiHost.value));
        toast.add({ severity: 'success', summary: t('web.admin.bind.bound_success'), life: 2000 });
        router.push({ name: 'dashboard', params: { apiHost: btoa(apiHost.value) } });
    } catch (err: any) {
        toast.add({
            severity: 'error',
            summary: t('web.admin.bind.bind_failed'),
            detail: String(err?.response?.data?.message ?? err?.message ?? err),
            life: 3000,
        });
    }
}

async function copyUrl() {
    if (!schemeUrl.value) return;
    try {
        await navigator.clipboard.writeText(schemeUrl.value);
        toast.add({ severity: 'success', summary: t('web.admin.bind.copied'), life: 1500 });
    } catch {
        /* ignore */
    }
}

watch(apiHost, async () => {
    await refreshStatus();
});

onMounted(refreshStatus);
</script>

<template>
    <div class="flex items-center justify-center min-h-screen p-4">
        <Card class="w-full max-w-2xl p-6">
            <template #header>
                <h2 class="text-2xl font-semibold text-center">{{ t('web.admin.bind.title') }}</h2>
                <p class="text-sm text-center opacity-70 mt-2">{{ t('web.admin.bind.subtitle') }}</p>
            </template>
            <template #content>
                <Message v-if="loading" severity="info" :closable="false">{{ t('web.admin.bind.loading') }}</Message>

                <div v-if="status && !status.has_any_admin" class="grid md:grid-cols-2 gap-6">
                    <!-- QR + scheme URL -->
                    <div class="flex flex-col items-center">
                        <div v-if="qrDataUrl" class="border rounded-lg p-3 bg-white">
                            <img :src="qrDataUrl" :alt="t('web.admin.bind.qr_alt')" />
                        </div>
                        <div v-else class="opacity-70 py-8">{{ t('web.admin.bind.no_token') }}</div>

                        <div class="mt-4 w-full">
                            <label class="text-sm font-medium block mb-1">{{ t('web.admin.bind.scheme_url') }}</label>
                            <div class="flex gap-2">
                                <InputText :value="schemeUrl" readonly class="flex-1" size="small" />
                                <Button icon="pi pi-copy" severity="secondary" @click="copyUrl" />
                            </div>
                        </div>
                    </div>

                    <!-- Local credentials form (fallback) -->
                    <form @submit.prevent="onSubmit" class="space-y-4">
                        <p class="text-sm opacity-80">{{ t('web.admin.bind.form_hint') }}</p>
                        <div class="p-field">
                            <label for="u" class="block text-sm font-medium">{{ t('web.admin.bind.username') }}</label>
                            <InputText id="u" v-model="username" required class="w-full" />
                        </div>
                        <div class="p-field">
                            <label for="p" class="block text-sm font-medium">{{ t('web.admin.bind.password') }}</label>
                            <Password id="p" v-model="password" required toggleMask :feedback="false" class="w-full" />
                        </div>
                        <Button :label="t('web.admin.bind.submit')" type="submit" class="w-full" />
                    </form>
                </div>

                <Button icon="pi pi-language" type="button"
                    class="rounded-full absolute top-4 right-4 z-10"
                    style="box-shadow: 0 2px 8px rgba(0,0,0,0.08);" severity="contrast"
                    @click="I18nUtils.toggleLanguage"
                    :aria-label="t('web.main.language')" />
            </template>
        </Card>
    </div>
</template>
