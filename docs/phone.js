/* RubyDown phone page. Static: it finds the paired computer and talks to it directly.
   The pairing key stays in the part of the address after "#", which is never sent to a server. */
(() => {
    'use strict';

    const TEXT = {
        he: {
            connecting: 'מתחבר למחשב…', connected: '● מחובר למחשב', offline: 'המחשב לא זמין',
            not_paired_title: 'צריך לסרוק את הקוד', not_paired_text: 'במחשב, פתח את RubyDown, לחץ על "חיבור לטלפון" וסרוק את קוד ה-QR עם מצלמת הטלפון.',
            offline_title: 'לא הצלחנו להגיע למחשב', offline_text: 'ודא שהמחשב דלוק ומחובר לאינטרנט, ש-RubyDown פועל ושהחיבור לטלפון מופעל. אם יצרת במחשב קוד חדש, צריך לסרוק אותו מחדש.',
            replace_pairing: 'להתחבר למחשב אחר? אשר רק אם סרקת עכשיו קוד מהמחשב שלך.',
            retry: 'נסה שוב', url_label: 'קישור להורדה', paste: 'הדבק', video: 'וידאו', audio: 'מוזיקה', quality: 'איכות',
            download: 'הורדה', cancel: 'ביטול', save: 'שמור בטלפון', again: 'הורדה נוספת',
            starting: 'המחשב מתחיל להוריד…', downloading: 'המחשב מוריד…', processing: 'המחשב מעבד את הקובץ…',
            ready: 'מוכן. לחץ על "שמור בטלפון".', cancelled: 'ההורדה בוטלה.', failed: 'ההורדה נכשלה.',
            bad_url: 'הקישור אינו תקין.', unsupported: 'לא ניתן להוריד את הקישור הזה מהטלפון. אפשר לנסות אותו בתוכנה במחשב.', busy: 'כבר רצות שתי הורדות. חכה שאחת תסתיים.', no_url: 'הדבק קודם קישור.',
            lost: 'החיבור למחשב נותק. מנסה שוב…', gone: 'ההורדה כבר לא קיימת במחשב. נסה להוריד שוב.',
            home_title: 'הוספת אייקון למסך הבית',
            home_ios: ['פתח את הדף הזה בדפדפן Safari.', 'לחץ על כפתור השיתוף (ריבוע עם חץ כלפי מעלה).', 'בחר "הוסף למסך הבית" ולחץ "הוסף".'],
            home_android: ['פתח את הדף הזה בדפדפן Chrome.', 'לחץ על שלוש הנקודות בפינה.', 'בחר "הוסף למסך הבית" ואשר.'],
            saved_ios_title: 'שמירה באייפון',
            saved_ios: ['אשר את ההורדה. הקובץ נשמר באפליקציית "קבצים", בתיקיית "הורדות".', 'כדי שסרטון יופיע בגלריה: פתח אותו ב"קבצים", לחץ על כפתור השיתוף ובחר "שמור וידאו".'],
            saved_android_title: 'שמירה באנדרואיד',
            saved_android: ['הקובץ נשמר בתיקיית "הורדות" בטלפון.']
        },
        en: {
            connecting: 'Connecting to your computer…', connected: '● Connected to your computer', offline: 'Computer unavailable',
            not_paired_title: 'Scan the code first', not_paired_text: 'On your computer, open RubyDown, press "Connect phone" and scan the QR code with your phone camera.',
            offline_title: 'Could not reach your computer', offline_text: 'Check that the computer is on and online, RubyDown is running and phone access is turned on. If you created a new code on the computer, scan it again.',
            replace_pairing: 'Connect to a different computer? Confirm only if you just scanned a code from your own computer.',
            retry: 'Try again', url_label: 'Link to download', paste: 'Paste', video: 'Video', audio: 'Music', quality: 'Quality',
            download: 'Download', cancel: 'Cancel', save: 'Save to phone', again: 'Download another',
            starting: 'Your computer is starting…', downloading: 'Your computer is downloading…', processing: 'Your computer is processing the file…',
            ready: 'Ready. Press "Save to phone".', cancelled: 'Download cancelled.', failed: 'The download failed.',
            bad_url: 'This link is not valid.', unsupported: 'This link cannot be downloaded from the phone. Try it in the app on your computer.', busy: 'Two downloads are already running. Wait for one to finish.', no_url: 'Paste a link first.',
            lost: 'Lost the connection to your computer. Retrying…', gone: 'This download no longer exists on the computer. Download it again.',
            home_title: 'Add an icon to your home screen',
            home_ios: ['Open this page in Safari.', 'Press the Share button (a square with an arrow).', 'Choose "Add to Home Screen" and press "Add".'],
            home_android: ['Open this page in Chrome.', 'Press the three dots in the corner.', 'Choose "Add to Home screen" and confirm.'],
            saved_ios_title: 'Saving on iPhone',
            saved_ios: ['Confirm the download. The file is saved in the Files app, in Downloads.', 'To see a video in Photos: open it in Files, press Share and choose "Save Video".'],
            saved_android_title: 'Saving on Android',
            saved_android: ['The file is saved in the Downloads folder of your phone.']
        },
        ru: {
            connecting: 'Подключение к компьютеру…', connected: '● Подключено к компьютеру', offline: 'Компьютер недоступен',
            not_paired_title: 'Сначала отсканируйте код', not_paired_text: 'На компьютере откройте RubyDown, нажмите «Подключить телефон» и отсканируйте QR-код камерой телефона.',
            offline_title: 'Не удалось связаться с компьютером', offline_text: 'Проверьте, что компьютер включён и в сети, RubyDown запущен, а доступ с телефона включён. Если на компьютере создан новый код, отсканируйте его заново.',
            replace_pairing: 'Подключиться к другому компьютеру? Подтвердите, только если вы сейчас отсканировали код со своего компьютера.',
            retry: 'Повторить', url_label: 'Ссылка для загрузки', paste: 'Вставить', video: 'Видео', audio: 'Музыка', quality: 'Качество',
            download: 'Скачать', cancel: 'Отмена', save: 'Сохранить в телефон', again: 'Скачать ещё',
            starting: 'Компьютер начинает загрузку…', downloading: 'Компьютер скачивает…', processing: 'Компьютер обрабатывает файл…',
            ready: 'Готово. Нажмите «Сохранить в телефон».', cancelled: 'Загрузка отменена.', failed: 'Не удалось скачать.',
            bad_url: 'Неверная ссылка.', unsupported: 'Эту ссылку нельзя скачать с телефона. Попробуйте в программе на компьютере.', busy: 'Уже идут две загрузки. Дождитесь окончания одной.', no_url: 'Сначала вставьте ссылку.',
            lost: 'Связь с компьютером потеряна. Повтор…', gone: 'Этой загрузки на компьютере больше нет. Скачайте заново.',
            home_title: 'Добавить значок на экран «Домой»',
            home_ios: ['Откройте эту страницу в Safari.', 'Нажмите кнопку «Поделиться» (квадрат со стрелкой).', 'Выберите «На экран “Домой”» и нажмите «Добавить».'],
            home_android: ['Откройте эту страницу в Chrome.', 'Нажмите на три точки в углу.', 'Выберите «Добавить на главный экран» и подтвердите.'],
            saved_ios_title: 'Сохранение на iPhone',
            saved_ios: ['Подтвердите загрузку. Файл сохранится в приложении «Файлы», в «Загрузках».', 'Чтобы видео появилось в «Фото»: откройте его в «Файлах», нажмите «Поделиться» и выберите «Сохранить видео».'],
            saved_android_title: 'Сохранение на Android',
            saved_android: ['Файл сохранён в папке «Загрузки» телефона.']
        }
    };

    const QUALITIES = {
        video: [['1080', '1080p'], ['720', '720p'], ['480', '480p']],
        audio: [['mp3_320', 'MP3'], ['m4a', 'M4A']]
    };

    const language = (navigator.language || 'he').slice(0, 2).toLowerCase();
    const lang = language === 'he' || language === 'iw' ? 'he' : language === 'ru' ? 'ru' : 'en';
    const T = TEXT[lang];
    const isIOS = /iPhone|iPad|iPod/.test(navigator.userAgent) ||
        (navigator.userAgent.includes('Macintosh') && navigator.maxTouchPoints > 1);

    const $ = id => document.getElementById(id);
    const encoder = new TextEncoder();

    let key = null;      // raw pairing key
    let token = '';      // API password, derived from the key
    let computer = '';   // current tunnel address
    let mediaType = 'video';
    let jobId = null;
    let pollTimer = null;

    function store(name, value) {
        try {
            if (value === null) localStorage.removeItem(name);
            else localStorage.setItem(name, value);
        } catch { /* private browsing */ }
    }
    function stored(name) {
        try { return localStorage.getItem(name); } catch { return null; }
    }

    function fromBase64Url(text) {
        const binary = atob(text.replace(/-/g, '+').replace(/_/g, '/'));
        return Uint8Array.from(binary, c => c.charCodeAt(0));
    }
    function toBase64Url(bytes) {
        return btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
    }

    async function derive(label) {
        const hmacKey = await crypto.subtle.importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
        return new Uint8Array(await crypto.subtle.sign('HMAC', hmacKey, encoder.encode('rubydown:' + label)));
    }

    /* Reads the computer's latest address from the relay. Only messages sealed with our key count. */
    async function findComputer() {
        const topic = 'rd' + Array.from(await derive('topic'), b => b.toString(16).padStart(2, '0')).join('').slice(0, 40);
        const aesKey = await crypto.subtle.importKey('raw', await derive('encrypt'), 'AES-GCM', false, ['decrypt']);
        const response = await fetch(`https://ntfy.sh/${topic}/json?poll=1&since=12h`, { cache: 'no-store' });
        if (!response.ok) throw new Error('relay');
        let newest = null;
        for (const line of (await response.text()).split('\n')) {
            try {
                const message = JSON.parse(line);
                if (message.event !== 'message') continue;
                const data = fromBase64Url(message.message);
                const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: data.slice(0, 12) }, aesKey, data.slice(12));
                const found = JSON.parse(new TextDecoder().decode(plain));
                if (/^https:\/\/[a-z0-9-]+\.trycloudflare\.com$/.test(found.url) && (!newest || found.ts >= newest.ts)) {
                    newest = found;
                }
            } catch { /* not ours */ }
        }
        if (!newest) throw new Error('not found');
        return newest.url;
    }

    async function api(path, body) {
        const controller = new AbortController();
        const timer = setTimeout(() => controller.abort(), 20000);
        try {
            const response = await fetch(computer + path, {
                method: body ? 'POST' : 'GET',
                headers: Object.assign({ Authorization: 'Bearer ' + token }, body ? { 'Content-Type': 'application/json' } : {}),
                body: body ? JSON.stringify(body) : undefined,
                signal: controller.signal
            });
            const data = await response.json().catch(() => ({}));
            return { status: response.status, data };
        } finally {
            clearTimeout(timer);
        }
    }

    function show(section) {
        $('notPaired').hidden = section !== 'notPaired';
        $('offline').hidden = section !== 'offline';
        $('form').hidden = section !== 'form';
        $('job').hidden = section !== 'job';
    }

    function setConnection(text, ok) {
        $('connection').textContent = text;
        $('connection').classList.toggle('ok', Boolean(ok));
    }

    async function connect() {
        show(null);
        setConnection(T.connecting);
        try {
            computer = await findComputer();
            const { status } = await api('/api/ping');
            if (status !== 200) throw new Error('ping');
        } catch {
            setConnection(T.offline);
            show('offline');
            return;
        }
        setConnection(T.connected, true);
        jobId = stored('rubydown-job');
        if (jobId) {
            showJob();
            poll();
        } else {
            show('form');
        }
    }

    function fillList(element, items) {
        element.replaceChildren(...items.map(text => {
            const li = document.createElement('li');
            li.textContent = text;
            return li;
        }));
    }

    function chooseType(type) {
        mediaType = type;
        document.querySelectorAll('[data-type]').forEach(b => b.setAttribute('aria-pressed', String(b.dataset.type === type)));
        $('quality').replaceChildren(...QUALITIES[type].map(([value, label]) => new Option(label, value)));
    }

    function formError(text) {
        $('formError').textContent = text;
        $('formError').hidden = !text;
    }

    async function startDownload(event) {
        event.preventDefault();
        formError('');
        let url = $('url').value.trim();
        if (!url) return formError(T.no_url);
        // Shared text often has a title before the link
        const link = url.match(/https?:\/\/\S+/);
        url = link ? link[0] : 'https://' + url;
        $('downloadBtn').disabled = true;
        try {
            const { status, data } = await api('/api/download', { url, media_type: mediaType, quality: $('quality').value });
            if (status === 401) return connect();
            if (!data.success) return formError(T[data.code] || T.failed);
            jobId = data.job_id;
            store('rubydown-job', jobId);
            $('url').value = '';
            showJob();
            poll();
        } catch {
            connect();
        } finally {
            $('downloadBtn').disabled = false;
        }
    }

    function showJob() {
        $('jobName').textContent = '';
        $('jobBar').value = 0;
        $('jobBar').hidden = false;
        $('jobText').textContent = T.starting;
        $('cancelBtn').hidden = false;
        $('saveBtn').hidden = true;
        $('savedNote').hidden = true;
        $('againBtn').hidden = true;
        show('job');
    }

    function endJob(text) {
        $('jobText').textContent = text;
        $('jobBar').hidden = true;
        $('cancelBtn').hidden = true;
        $('againBtn').hidden = false;
    }

    async function poll() {
        clearTimeout(pollTimer);
        const current = jobId;
        let result;
        try {
            result = await api('/api/jobs/' + current);
        } catch {
            result = null;
        }
        if (current !== jobId) return;
        if (!result || !result.data.job) {
            if (result && (result.status === 404 || result.status === 401)) return endJob(T.gone);
            $('jobText').textContent = T.lost;
            // The computer may have restarted and moved to a new address
            try { computer = await findComputer(); } catch { /* keep trying */ }
            pollTimer = setTimeout(poll, 4000);
            return;
        }
        const job = result.data.job;
        setConnection(T.connected, true);
        $('jobName').textContent = job.filename || '';
        $('jobBar').value = job.progress || 0;
        if (job.status === 'completed') {
            endJob(T.ready);
            $('saveBtn').href = computer + job.file;
            $('saveBtn').hidden = false;
        } else if (job.status === 'error') {
            endJob(T[job.code] || job.error || T.failed);
        } else if (job.status === 'cancelled') {
            endJob(T.cancelled);
        } else {
            $('jobText').textContent = (T[job.status] || T.downloading) + ' ' + Math.round(job.progress || 0) + '%';
            pollTimer = setTimeout(poll, 1500);
        }
    }

    function reset() {
        clearTimeout(pollTimer);
        jobId = null;
        store('rubydown-job', null);
        show('form');
    }

    function init() {
        document.documentElement.lang = lang;
        document.documentElement.dir = lang === 'he' ? 'rtl' : 'ltr';
        document.querySelectorAll('[data-t]').forEach(el => { el.textContent = T[el.dataset.t]; });

        fillList($('homeSteps'), isIOS ? T.home_ios : T.home_android);
        $('savedTitle').textContent = isIOS ? T.saved_ios_title : T.saved_android_title;
        fillList($('savedSteps'), isIOS ? T.saved_ios : T.saved_android);

        chooseType('video');
        document.querySelectorAll('[data-type]').forEach(b => b.addEventListener('click', () => chooseType(b.dataset.type)));
        $('form').addEventListener('submit', startDownload);
        $('retryBtn').addEventListener('click', connect);
        $('againBtn').addEventListener('click', reset);
        $('cancelBtn').addEventListener('click', () => api(`/api/jobs/${jobId}/cancel`, {}).then(poll, poll));
        $('saveBtn').addEventListener('click', () => { $('savedNote').hidden = false; });
        $('pasteBtn').addEventListener('click', async () => {
            try {
                $('url').value = await navigator.clipboard.readText();
            } catch {
                $('url').focus();
            }
        });

        const standalone = navigator.standalone || matchMedia('(display-mode: standalone)').matches;
        pair(standalone);
        window.addEventListener('hashchange', () => pair(standalone));
    }

    async function pair(standalone) {
        const fromAddress = location.hash.slice(1);
        const known = stored('rubydown-key');
        let text = /^[A-Za-z0-9_-]{43}$/.test(fromAddress) ? fromAddress : known;
        // A link from someone else must not silently switch the phone to their computer
        if (known && text !== known && !confirm(T.replace_pairing)) text = known;
        if (!text) {
            setConnection('');
            show('notPaired');
            return;
        }
        if (text !== stored('rubydown-key')) store('rubydown-job', null);
        store('rubydown-key', text);
        // Keep the key in the address, so a home screen icon includes it
        if (fromAddress !== text) history.replaceState(null, '', '#' + text);
        key = fromBase64Url(text);
        token = toBase64Url(await derive('api'));
        $('homeHelp').hidden = Boolean(standalone);
        connect();
    }

    init();
})();
