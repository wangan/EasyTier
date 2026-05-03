import { createApp } from 'vue'
import 'easytier-frontend-lib/style.css'
import './style.css'
import App from './App.vue'
import EasytierFrontendLib from 'easytier-frontend-lib'
import PrimeVue from 'primevue/config'
import Aura from '@primeuix/themes/aura';
import ConfirmationService from 'primevue/confirmationservice';
import { I18nUtils } from 'easytier-frontend-lib'

import { createRouter, createWebHashHistory } from 'vue-router'
import MainPage from './components/MainPage.vue'
import Login from './components/Login.vue'
import DeviceList from './components/DeviceList.vue'
import DeviceManagement from './components/DeviceManagement.vue'
import Dashboard from './components/Dashboard.vue'
import DialogService from 'primevue/dialogservice';
import ToastService from 'primevue/toastservice';
import ConfigGenerator from './components/ConfigGenerator.vue'
import BindAdmin from './components/BindAdmin.vue'
import PendingClients from './components/PendingClients.vue'
import AdminList from './components/AdminList.vue'
import ApiClient from './modules/api'
import { getInitialApiHost } from './modules/api-host'

const routes = [
    {
        path: '/auth', children: [
            {
                name: 'login',
                path: '',
                component: Login,
                alias: 'login',
                props: { isRegistering: false }
            },
            {
                name: 'register',
                path: 'register',
                component: Login,
                props: { isRegistering: true }
            }
        ]
    },
    {
        path: '/h/:apiHost', component: MainPage, children: [
            {
                path: '',
                alias: 'dashboard',
                name: 'dashboard',
                component: Dashboard,
            },
            {
                path: 'deviceList',
                name: 'deviceList',
                component: DeviceList,
                children: [
                    {
                        path: 'device/:deviceId/:instanceId?',
                        name: 'deviceManagement',
                        component: DeviceManagement,
                    }
                ]
            },
            {
                path: 'admin/pending',
                name: 'adminPending',
                component: PendingClients,
            },
            {
                path: 'admin/admins',
                name: 'adminList',
                component: AdminList,
            },
        ]
    },
    {
        path: '/bind-admin',
        name: 'bindAdmin',
        component: BindAdmin,
    },
    {
        path: '/:pathMatch(.*)*', name: 'notFound', redirect: () => {
            let apiHost = localStorage.getItem('apiHost');
            if (apiHost) {
                return { name: 'dashboard', params: { apiHost: apiHost } }
            } else {
                return { name: 'login' }
            }
        }
    },
    {
        path: '/config_generator',
        component: ConfigGenerator,
    }
]

const router = createRouter({
    history: createWebHashHistory(),
    routes,
})

// Gate the app: if the server has no administrator bound yet, force-redirect
// every unauthenticated route to `/bind-admin` so the first admin can be
// created before anything else happens.
router.beforeEach(async (to) => {
    if (to.name === 'bindAdmin' || to.name === 'notFound') return true;
    try {
        const host = to.params.apiHost
            ? atob(to.params.apiHost as string)
            : getInitialApiHost();
        if (!host) return true;
        const status = await new ApiClient(host).admin_bind_status();
        if (!status.has_any_admin) {
            return { name: 'bindAdmin' };
        }
    } catch {
        /* ignore — don't block on transient server errors */
    }
    return true;
});

const app = createApp(App)

// Use i18n
app.use(I18nUtils.i18n)

app.use(PrimeVue,
    {
        theme: {
            preset: Aura,
            options: {
                prefix: 'p',
                darkModeSelector: 'system',
                cssLayer: {
                    name: 'primevue',
                    order: 'tailwind-base, primevue, tailwind-utilities'
                }
            }
        }
    }
).use(ToastService as any).use(DialogService as any).use(router).use(ConfirmationService as any).use(EasytierFrontendLib).mount('#app')
