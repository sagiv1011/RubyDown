/* RubyDown phone page. Static: it finds the paired computer and talks to it directly.
   The pairing key stays in the part of the address after "#", which is never sent to a server. */
(() => {
    'use strict';

    const TEXT = {
        he: {
            connecting: 'מתחבר למחשב…', connected: '● מחובר למחשב', offline: 'המחשב לא זמין',
            not_paired_title: 'צריך לסרוק את הקוד',
            offline_title: 'לא הצלחנו להגיע למחשב', offline_text: 'ודא שהמחשב דלוק ומחובר לאינטרנט, ש-RubyDown פועל ושהחיבור לטלפון מופעל. אם יצרת במחשב קוד חדש, צריך לסרוק אותו מחדש.',
            replace_pairing: 'להתחבר למחשב אחר? אשר רק אם סרקת עכשיו קוד מהמחשב שלך.',
            retry: 'נסה שוב', url_label: 'קישור, או מילים לחיפוש ביוטיוב', paste: 'הדבק', video: 'וידאו', audio: 'מוזיקה', quality: 'איכות',
            download: 'הורדה', cancel: 'ביטול', save: 'ההורדה לא התחילה? לחץ כאן', again: 'הורדה נוספת',
            starting: 'המחשב מתחיל להוריד…', downloading: 'המחשב מוריד…', processing: 'המחשב מעבד את הקובץ…',
            ready: 'מוכן. הקובץ נשמר בטלפון.', cancelled: 'ההורדה בוטלה.', failed: 'ההורדה נכשלה.',
            bad_url: 'הקישור אינו תקין.', unsupported: 'לא ניתן להוריד את הקישור הזה מהטלפון. אפשר לנסות אותו בתוכנה במחשב.', busy: 'כבר רצות שתי הורדות. חכה שאחת תסתיים.', no_url: 'הדבק קודם קישור.',
            lost: 'החיבור למחשב נותק. מנסה שוב…', gone: 'ההורדה כבר לא קיימת במחשב. נסה להוריד שוב.',
            saved_ios_title: 'שמירה באייפון',
            saved_ios: ['אשר את ההורדה. הקובץ נשמר באפליקציית "קבצים", בתיקיית "הורדות".', 'כדי שסרטון יופיע בגלריה: פתח אותו ב"קבצים", לחץ על כפתור השיתוף ובחר "שמור וידאו".'],
            saved_android_title: 'שמירה באנדרואיד',
            saved_android: ['הקובץ נשמר בתיקיית "הורדות" בטלפון.']
        },
        en: {
            connecting: 'Connecting to your computer…', connected: '● Connected to your computer', offline: 'Computer unavailable',
            not_paired_title: 'Scan the code first',
            offline_title: 'Could not reach your computer', offline_text: 'Check that the computer is on and online, RubyDown is running and phone access is turned on. If you created a new code on the computer, scan it again.',
            replace_pairing: 'Connect to a different computer? Confirm only if you just scanned a code from your own computer.',
            retry: 'Try again', url_label: 'A link, or words to search on YouTube', paste: 'Paste', video: 'Video', audio: 'Music', quality: 'Quality',
            download: 'Download', cancel: 'Cancel', save: 'Download did not start? Tap here', again: 'Download another',
            starting: 'Your computer is starting…', downloading: 'Your computer is downloading…', processing: 'Your computer is processing the file…',
            ready: 'Ready. The file is being saved to your phone.', cancelled: 'Download cancelled.', failed: 'The download failed.',
            bad_url: 'This link is not valid.', unsupported: 'This link cannot be downloaded from the phone. Try it in the app on your computer.', busy: 'Two downloads are already running. Wait for one to finish.', no_url: 'Paste a link first.',
            lost: 'Lost the connection to your computer. Retrying…', gone: 'This download no longer exists on the computer. Download it again.',
            saved_ios_title: 'Saving on iPhone',
            saved_ios: ['Confirm the download. The file is saved in the Files app, in Downloads.', 'To see a video in Photos: open it in Files, press Share and choose "Save Video".'],
            saved_android_title: 'Saving on Android',
            saved_android: ['The file is saved in the Downloads folder of your phone.']
        },
        ru: {
            connecting: 'Подключение к компьютеру…', connected: '● Подключено к компьютеру', offline: 'Компьютер недоступен',
            not_paired_title: 'Сначала отсканируйте код',
            offline_title: 'Не удалось связаться с компьютером', offline_text: 'Проверьте, что компьютер включён и в сети, RubyDown запущен, а доступ с телефона включён. Если на компьютере создан новый код, отсканируйте его заново.',
            replace_pairing: 'Подключиться к другому компьютеру? Подтвердите, только если вы сейчас отсканировали код со своего компьютера.',
            retry: 'Повторить', url_label: 'Ссылка или слова для поиска на YouTube', paste: 'Вставить', video: 'Видео', audio: 'Музыка', quality: 'Качество',
            download: 'Скачать', cancel: 'Отмена', save: 'Загрузка не началась? Нажмите здесь', again: 'Скачать ещё',
            starting: 'Компьютер начинает загрузку…', downloading: 'Компьютер скачивает…', processing: 'Компьютер обрабатывает файл…',
            ready: 'Готово. Файл сохраняется в телефон.', cancelled: 'Загрузка отменена.', failed: 'Не удалось скачать.',
            bad_url: 'Неверная ссылка.', unsupported: 'Эту ссылку нельзя скачать с телефона. Попробуйте в программе на компьютере.', busy: 'Уже идут две загрузки. Дождитесь окончания одной.', no_url: 'Сначала вставьте ссылку.',
            lost: 'Связь с компьютером потеряна. Повтор…', gone: 'Этой загрузки на компьютере больше нет. Скачайте заново.',
            saved_ios_title: 'Сохранение на iPhone',
            saved_ios: ['Подтвердите загрузку. Файл сохранится в приложении «Файлы», в «Загрузках».', 'Чтобы видео появилось в «Фото»: откройте его в «Файлах», нажмите «Поделиться» и выберите «Сохранить видео».'],
            saved_android_title: 'Сохранение на Android',
            saved_android: ['Файл сохранён в папке «Загрузки» телефона.']
        }
    };

    const AUDIO_QUALITIES = [['mp3_320', 'MP3 320'], ['mp3_192', 'MP3 192'], ['m4a', 'M4A']];
    const PLAYER_ORIGIN = 'https://www.youtube-nocookie.com';

    Object.assign(TEXT.he, {
        not_paired_text: 'במחשב, פתח את RubyDown, היכנס להגדרות (גלגל השיניים) ← "חיבור לטלפון", וסרוק את קוד ה-QR עם מצלמת הטלפון.',
        approval_title: 'חיבור הטלפון למחשב', waiting: 'ממתין לקוד',
        approval_code_needed: 'במחשב, ליד קוד ה-QR, מופיע מספר בן 6 ספרות. הקלד אותו כאן.',
        approval_wrong: 'הקוד שגוי. בדוק במחשב והקלד שוב.',
        approval_wait: 'יותר מדי ניסיונות שגויים. המתן דקה והקלד את הקוד החדש שמופיע במחשב.',
        approval_closed: 'במחשב, פתח את RubyDown ← הגדרות (גלגל השיניים) ← "חיבור לטלפון".',
        approval_full: 'יש במחשב יותר מדי טלפונים מחוברים. בהגדרות ← "חיבור לטלפון" נתק אחד מהם.',
        code_label: 'הקוד שמופיע במחשב', name_label: 'שם הטלפון (כך יופיע במחשב)', connect_btn: 'התחבר',
        limited_quality: 'יוטיוב מגביל כרגע את המחשב שלך, ולכן יש רק איכות נמוכה. בדרך כלל זה עובר תוך כמה שעות.',
        privacy: '🔒 החיבור הוא למחשב שלך בלבד. RubyDown לא אוספת ולא שומרת מידע עליך או על ההורדות שלך.'
    });
    Object.assign(TEXT.en, {
        not_paired_text: 'On your computer, open RubyDown, go to Settings (the gear) → "Connect phone", and scan the QR code with your phone camera.',
        approval_title: 'Connect this phone to your computer', waiting: 'Waiting for the code',
        approval_code_needed: 'Your computer shows a 6 digit number next to the QR code. Type it here.',
        approval_wrong: 'Wrong code. Check the computer and type it again.',
        approval_wait: 'Too many wrong tries. Wait a minute, then type the new code shown on the computer.',
        approval_closed: 'On your computer, open RubyDown → Settings (the gear) → "Connect phone".',
        approval_full: 'Your computer has too many connected phones. Disconnect one in Settings → "Connect phone".',
        code_label: 'The code on your computer', name_label: 'Name of this phone (shown on the computer)', connect_btn: 'Connect',
        limited_quality: 'YouTube is limiting your computer right now, so only a low quality is offered. This usually passes within a few hours.',
        privacy: '🔒 You connect to your own computer only. RubyDown does not collect or keep information about you or your downloads.'
    });
    Object.assign(TEXT.ru, {
        not_paired_text: 'На компьютере откройте RubyDown, зайдите в Настройки (шестерёнка) → «Подключить телефон» и отсканируйте QR-код камерой телефона.',
        approval_title: 'Подключение телефона к компьютеру', waiting: 'Ожидание кода',
        approval_code_needed: 'На компьютере рядом с QR-кодом показано число из 6 цифр. Введите его здесь.',
        approval_wrong: 'Неверный код. Проверьте компьютер и введите снова.',
        approval_wait: 'Слишком много неверных попыток. Подождите минуту и введите новый код с компьютера.',
        approval_closed: 'На компьютере откройте RubyDown → Настройки (шестерёнка) → «Подключить телефон».',
        approval_full: 'К компьютеру подключено слишком много телефонов. Отключите один в Настройках → «Подключить телефон».',
        code_label: 'Код с компьютера', name_label: 'Название телефона (видно на компьютере)', connect_btn: 'Подключить',
        limited_quality: 'YouTube сейчас ограничивает ваш компьютер, поэтому доступно только низкое качество. Обычно это проходит за несколько часов.',
        privacy: '🔒 Вы подключаетесь только к своему компьютеру. RubyDown не собирает и не хранит сведения о вас и ваших загрузках.'
    });

    Object.assign(TEXT.he, {
        install: 'התקן כאפליקציה',
        home_title: 'התקנה כאפליקציה בטלפון',
        home_ios: ['פתח את הדף הזה בדפדפן Safari.', 'לחץ על כפתור השיתוף (ריבוע עם חץ כלפי מעלה).', 'בחר "הוסף למסך הבית", ודא ש"פתח כיישום אינטרנט" מופעל אם הוא מופיע, ולחץ "הוסף".'],
        home_android: ['פתח את הדף הזה בדפדפן Chrome.', 'לחץ על שלוש הנקודות בפינה.', 'בחר "התקנת אפליקציה" או "הוסף למסך הבית" ואשר.'],
        saved_ios_app: ['אם נפתחה תצוגה של הקובץ, לחץ על כפתור השיתוף.', 'לסרטון בגלריה בחר "שמור וידאו", ולכל קובץ אחר "שמור בקבצים".', 'לחץ "סיום" כדי לחזור ל-RubyDown.'],
        check: 'המשך', checking: 'המחשב בודק את הקישור…', image: 'תמונה', best: 'הכי טובה', max: '(מקסימום)',
        quality_warning: 'מעל 1080p: ייתכן שהסרטון לא יישמר בגלריה של אייפון.',
        trim: 'חיתוך קטע', set_start: 'התחל כאן', set_end: 'סיים כאן', play_range: 'נגן קטע', from: 'התחלה', to: 'סיום',
        time_hint: 'הפעל את הסרטון ולחץ "התחל כאן" ו"סיים כאן", או הקלד דקות:שניות (למשל 1:30).', bad_time: 'זמן החיתוך אינו תקין. הסיום חייב להיות אחרי ההתחלה.',
        file_name: 'שם הקובץ', history_title: 'הורדות אחרונות', history_clear: 'נקה היסטוריה', history_again: 'שוב', history_empty: '', busy_check: 'המחשב עדיין בודק קישור אחר. נסה שוב בעוד רגע.', size: 'גודל משוער:', sizing: 'מחשב את גודל התמונה…',
        searching: 'המחשב מחפש ביוטיוב…', no_results: 'לא נמצאו תוצאות. נסה מילים אחרות.', results_title: 'תוצאות מיוטיוב', more_results: 'הבא ←', prev_results: '→ הקודם', back_to_results: '→ חזרה לתוצאות החיפוש'
    });
    Object.assign(TEXT.en, {
        install: 'Install as an app',
        home_title: 'Install as an app on your phone',
        home_ios: ['Open this page in Safari.', 'Press the Share button (a square with an arrow).', 'Choose "Add to Home Screen", keep "Open as Web App" on if you see it, and press "Add".'],
        home_android: ['Open this page in Chrome.', 'Press the three dots in the corner.', 'Choose "Install app" or "Add to Home screen" and confirm.'],
        saved_ios_app: ['If the file opens on screen, press the Share button.', 'For a video in Photos choose "Save Video", for any other file "Save to Files".', 'Press "Done" to return to RubyDown.'],
        check: 'Continue', checking: 'Your computer is checking the link…', image: 'Image', best: 'Best available', max: '(maximum)',
        quality_warning: 'Above 1080p an iPhone may not be able to add the video to Photos.',
        trim: 'Cut a section', set_start: 'Start here', set_end: 'End here', play_range: 'Play section', from: 'Start', to: 'End',
        time_hint: 'Play the video and press "Start here" and "End here", or type minutes:seconds (for example 1:30).', bad_time: 'These times are not valid. The end must be after the start.',
        file_name: 'File name', history_title: 'Recent downloads', history_clear: 'Clear history', history_again: 'Again', history_empty: '', busy_check: 'Your computer is still checking another link. Try again in a moment.', size: 'Estimated size:', sizing: 'Checking the image size…',
        searching: 'Your computer is searching YouTube…', no_results: 'Nothing found. Try other words.', results_title: 'Results from YouTube', more_results: 'Next →', prev_results: '← Previous', back_to_results: '← Back to the search results'
    });
    Object.assign(TEXT.ru, {
        install: 'Установить как приложение',
        home_title: 'Установить как приложение на телефон',
        home_ios: ['Откройте эту страницу в Safari.', 'Нажмите кнопку «Поделиться» (квадрат со стрелкой).', 'Выберите «На экран “Домой”», оставьте включённым «Открывать как веб-приложение» и нажмите «Добавить».'],
        home_android: ['Откройте эту страницу в Chrome.', 'Нажмите на три точки в углу.', 'Выберите «Установить приложение» или «Добавить на главный экран» и подтвердите.'],
        saved_ios_app: ['Если файл открылся на экране, нажмите «Поделиться».', 'Для видео в «Фото» выберите «Сохранить видео», для других файлов «Сохранить в Файлы».', 'Нажмите «Готово», чтобы вернуться в RubyDown.'],
        check: 'Далее', checking: 'Компьютер проверяет ссылку…', image: 'Картинка', best: 'Лучшее', max: '(максимум)',
        quality_warning: 'Выше 1080p видео может не сохраниться в «Фото» на iPhone.',
        trim: 'Вырезать фрагмент', set_start: 'Начать здесь', set_end: 'Закончить здесь', play_range: 'Проиграть', from: 'Начало', to: 'Конец',
        time_hint: 'Запустите видео и нажмите «Начать здесь» и «Закончить здесь», или введите минуты:секунды (например 1:30).', bad_time: 'Неверное время. Конец должен быть позже начала.',
        file_name: 'Имя файла', history_title: 'Недавние загрузки', history_clear: 'Очистить историю', history_again: 'Ещё раз', history_empty: '', busy_check: 'Компьютер ещё проверяет другую ссылку. Повторите через минуту.', size: 'Примерный размер:', sizing: 'Определяем размер картинки…',
        searching: 'Компьютер ищет на YouTube…', no_results: 'Ничего не найдено. Попробуйте другие слова.', results_title: 'Результаты с YouTube', more_results: 'Далее →', prev_results: '← Назад', back_to_results: '← Назад к результатам'
    });

    const language = (navigator.language || 'he').slice(0, 2).toLowerCase();
    const lang = language === 'he' || language === 'iw' ? 'he' : language === 'ru' ? 'ru' : 'en';
    const T = TEXT[lang];
    const isIOS = /iPhone|iPad|iPod/.test(navigator.userAgent) ||
        (navigator.userAgent.includes('Macintosh') && navigator.maxTouchPoints > 1);

    // true when opened from the home screen icon, as an app
    const standalone = Boolean(navigator.standalone) || matchMedia('(display-mode: standalone)').matches;
    const $ = id => document.getElementById(id);
    const encoder = new TextEncoder();

    let key = null;      // raw pairing key
    let computerKey = null;  // checks that an address was really announced by that computer
    let token = '';      // API password, derived from the key
    let device = '';     // secret of this phone only, approved on the computer
    let approvalTimer = null;
    let approvalNumber = 0;  // only the latest approval check may update the screen
    let computer = '';   // current tunnel address
    let mediaType = 'video';
    let savedJob = null;
    let jobId = null;
    let pollTimer = null;
    let checked = null;      // the link whose details are on screen: { url, info }
    let checkNumber = 0;     // only the latest check may update the screen
    let found = null;        // the YouTube search on screen: { query, pages, page, fetched, more }
    let player = null;       // YouTube preview iframe
    let playerTime = 0;
    let stopAt = null;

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

    /* Reads the computer's latest address from the relay. Only messages signed by that computer count:
       anyone holding the link could write there, and we send our secret to this address. */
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
                const signed = await crypto.subtle.verify({ name: 'ECDSA', hash: 'SHA-256' }, computerKey,
                    fromBase64Url(found.sig), encoder.encode(`rubydown:address:${found.url}:${found.ts}`));
                if (signed && /^https:\/\/[a-z0-9-]+\.trycloudflare\.com$/.test(found.url) && (!newest || found.ts >= newest.ts)) {
                    newest = found;
                }
            } catch { /* not ours */ }
        }
        if (!newest) throw new Error('not found');
        return newest.url;
    }

    async function api(path, body, timeout = 20000) {
        const controller = new AbortController();
        const timer = setTimeout(() => controller.abort(), timeout);
        try {
            const response = await fetch(computer + path, {
                method: body ? 'POST' : 'GET',
                headers: Object.assign({ Authorization: 'Bearer ' + token, 'X-RubyDown-Device': device },
                    body ? { 'Content-Type': 'application/json' } : {}),
                body: body ? JSON.stringify(body) : undefined,
                signal: controller.signal
            });
            const data = await response.json().catch(() => ({}));
            return { status: response.status, data };
        } finally {
            clearTimeout(timer);
        }
    }

    /* Recent downloads: kept only on this phone. The files on the computer are temporary, so
       an entry offers to download the link again, not the old file. */
    const HISTORY_KEY = 'rubydown-history';
    const HISTORY_MAX = 30;

    function readHistory() {
        try {
            const list = JSON.parse(stored(HISTORY_KEY) || '[]');
            return Array.isArray(list) ? list : [];
        } catch { return []; }
    }

    function addHistory(entry) {
        const list = readHistory().filter(item => item.id !== entry.id);
        list.unshift(entry);
        store(HISTORY_KEY, JSON.stringify(list.slice(0, HISTORY_MAX)));
    }

    function renderHistory(visible) {
        const list = readHistory();
        $('history').hidden = !visible || list.length === 0;
        const box = $('historyList');
        box.replaceChildren();
        for (const item of list) {
            const row = document.createElement('li');
            const what = document.createElement('div');
            what.className = 'what';
            const name = document.createElement('p');
            name.className = 'file-name';
            name.dir = 'auto';
            name.textContent = item.name;
            const meta = document.createElement('p');
            meta.className = 'muted';
            meta.dir = 'auto';
            meta.textContent = [item.kind, new Date(item.time).toLocaleString(lang)].filter(Boolean).join(' · ');
            what.append(name, meta);
            row.append(what);
            if (item.url) {
                const again = document.createElement('button');
                again.type = 'button';
                again.textContent = T.history_again;
                again.addEventListener('click', () => {
                    $('url').value = item.url;
                    window.scrollTo({ top: 0 });
                    checkLink();
                });
                row.append(again);
            }
            box.append(row);
        }
    }

    // Starts the download of the finished file: no button to press
    function saveFile(address) {
        const link = document.createElement('a');
        link.href = address;
        link.rel = 'noopener';
        if (isIOS && standalone) link.target = '_blank';   // keeps a way back to the app
        document.body.append(link);
        link.click();
        link.remove();
    }

    function show(section) {
        $('notPaired').hidden = section !== 'notPaired';
        $('approval').hidden = section !== 'approval';
        $('offline').hidden = section !== 'offline';
        $('form').hidden = section !== 'form';
        $('job').hidden = section !== 'job';
        renderHistory(section === 'form');
    }

    function setConnection(text, ok) {
        $('connection').textContent = text;
        $('connection').classList.toggle('ok', Boolean(ok));
    }

    function stopWaiting() {
        clearTimeout(approvalTimer);
        approvalNumber++;
    }

    function offline() {
        setConnection(T.offline);
        show('offline');
    }

    /* Until this phone is approved: waits for the computer's settings to be open, then for the
       code shown there. Without a code it only asks what the computer is ready for. */
    async function askApproval(code) {
        stopWaiting();
        const number = approvalNumber;
        let result;
        try {
            result = await api('/api/pair', code ? { code, name: $('phoneName').value } : {});
        } catch {
            result = null;
        }
        if (number !== approvalNumber) return;
        if (!result || result.status !== 200) return offline();
        const { status } = result.data;
        if (status === 'approved') {
            store('rubydown-name', $('phoneName').value);
            return connect();
        }
        const canType = ['code_needed', 'wrong', 'wait'].includes(status);
        setConnection(T.waiting);
        $('approvalText').textContent = T['approval_' + status] || T.approval_closed;
        $('codeForm').hidden = !canType;
        if (status === 'wrong' || status === 'wait') $('pairCode').value = '';
        show('approval');
        approvalTimer = canType ? setTimeout(stillWaiting, 4000) : setTimeout(askApproval, 3000);
    }

    /* The computer shows the code only while a phone is waiting for it. This keeps saying so,
       and leaves the screen alone while the user types. */
    async function stillWaiting() {
        const number = approvalNumber;
        let status;
        try {
            status = (await api('/api/pair', {})).data.status;
        } catch { /* try again */ }
        if (number !== approvalNumber) return;
        if (['approved', 'closed', 'full'].includes(status)) return askApproval();
        approvalTimer = setTimeout(stillWaiting, 4000);
    }

    /* Browsers do not tell a web page the phone's Bluetooth name. Android gives the model. */
    async function suggestName() {
        let name = /iPad/.test(navigator.userAgent) || (isIOS && !/iPhone|iPod/.test(navigator.userAgent)) ? 'iPad'
            : isIOS ? 'iPhone' : /Android/.test(navigator.userAgent) ? 'Android' : 'Browser';
        try {
            const { model } = await navigator.userAgentData.getHighEntropyValues(['model']);
            if (model) name = model;
        } catch { /* not offered by this browser */ }
        if (!$('phoneName').value) $('phoneName').value = stored('rubydown-name') || name;
    }

    async function connect() {
        stopWaiting();
        show(null);
        setConnection(T.connecting);
        let approved;
        try {
            computer = await findComputer();
            const { status, data } = await api('/api/ping');
            if (status !== 200) throw new Error('ping');
            approved = data.approved;
        } catch {
            return offline();
        }
        if (!approved) return askApproval();
        setConnection(T.connected, true);
        jobId = stored('rubydown-job');
        if (jobId) {
            resumeJob();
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
        let options = AUDIO_QUALITIES;
        if (type === 'video') {
            const heights = checked ? checked.info.heights : [];
            // The first option is the best one, so it is selected by default
            options = heights.length
                ? heights.map((h, i) => [String(h), h + 'p' + (i === 0 ? ' ' + T.max : '')])
                : [['best', T.best]];
        }
        $('quality').replaceChildren(...options.map(([value, label]) => new Option(label, value)));
        $('qualityBox').hidden = type === 'image';
        $('trimArea').hidden = type === 'image';
        warnAboutQuality();
        if (type === 'image') askImageSize();
        showSize();
    }

    /* Measuring the picture takes the computer a few seconds, so it is asked only when needed.
       null means we are waiting for the answer. */
    async function askImageSize() {
        const link = checked;
        if (!link || !link.info.sizes || 'image' in link.info.sizes) return;
        const sizes = link.info.sizes;
        sizes.image = null;
        try {
            const { data } = await api('/api/image-size', { url: link.url }, 40000);
            if (!data.success) throw new Error('no size');
            sizes.image = data.size || 0;
        } catch {
            delete sizes.image;     // asked again the next time "image" is pressed
        }
        if (link === checked) showSize();
    }

    function formatSize(bytes) {
        const mb = bytes / (1024 * 1024);
        if (mb >= 1000) return (mb / 1024).toFixed(1) + ' GB';
        return (mb < 10 ? mb.toFixed(1) : Math.round(mb)) + ' MB';
    }

    /* The computer estimates the size of each quality; a cut section is its share of the whole.
       An older version on the computer sends no sizes, and then nothing is shown. */
    function showSize() {
        const info = checked && checked.info;
        const image = mediaType === 'image';
        let bytes = info && info.sizes ? info.sizes[image ? 'image' : $('quality').value] : 0;
        if (bytes && !image && info.duration && $('trimOn').checked) {
            const start = parseTime($('startTime').value) || 0;
            const end = Math.min(parseTime($('endTime').value) ?? info.duration, info.duration);
            if (end > start) bytes *= (end - start) / info.duration;
        }
        const waiting = image && bytes === null;
        $('size').textContent = waiting ? T.sizing : bytes ? T.size + ' ' + formatSize(bytes) : '';
        $('size').hidden = !bytes && !waiting;
    }

    function warnAboutQuality() {
        $('qualityWarning').hidden = !(isIOS && mediaType === 'video' && Number($('quality').value) > 1080);
    }

    /* "90", "1:30" or "1:02:03.5" to seconds. Empty is null, anything else NaN. */
    function parseTime(text) {
        const parts = text.trim().replace(',', '.').split(':');
        if (parts.length === 1 && !parts[0]) return null;
        if (parts.length > 3 || !parts.every(p => /^\d+(\.\d+)?$/.test(p))) return NaN;
        return parts.reduce((total, p) => total * 60 + Number(p), 0);
    }

    function formatTime(seconds) {
        const tenths = Math.round(seconds * 10);
        const h = Math.floor(tenths / 36000);
        const m = Math.floor(tenths / 600) % 60;
        const s = ((tenths % 600) / 10).toFixed(1).padStart(4, '0');
        return h ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
    }

    function tellPlayer(message) {
        if (player) player.contentWindow.postMessage(JSON.stringify({ id: 'rubydown', channel: 'widget', ...message }), PLAYER_ORIGIN);
    }

    function playerCommand(func, ...args) {
        tellPlayer({ event: 'command', func, args });
    }

    /* The preview is YouTube's own frame. We only exchange messages with it, none of its code runs here. */
    function showPlayer(videoId) {
        const wanted = Boolean(videoId) && /^[A-Za-z0-9_-]{11}$/.test(videoId) && $('trimOn').checked;
        $('player').hidden = !wanted;
        $('playerButtons').hidden = !wanted;
        if (!wanted || player) return;
        player = document.createElement('iframe');
        player.title = 'YouTube';
        player.allow = 'autoplay; encrypted-media';
        player.referrerPolicy = 'strict-origin-when-cross-origin';
        player.src = `${PLAYER_ORIGIN}/embed/${videoId}?enablejsapi=1&playsinline=1&rel=0&origin=${encodeURIComponent(location.origin)}`;
        const frame = player;
        frame.addEventListener('load', () => {
            // Asks the player to report its position; repeated because it may not be listening yet
            let tries = 0;
            const hello = setInterval(() => {
                if (frame !== player || ++tries > 10) return clearInterval(hello);
                tellPlayer({ event: 'listening' });
            }, 500);
        });
        $('player').replaceChildren(player);
    }

    function onPlayerMessage(event) {
        if (!player || event.origin !== PLAYER_ORIGIN || event.source !== player.contentWindow) return;
        let data;
        try { data = JSON.parse(event.data); } catch { return; }
        if (typeof data?.info?.currentTime !== 'number') return;
        playerTime = data.info.currentTime;
        if (stopAt !== null && playerTime >= stopAt) {
            stopAt = null;
            playerCommand('pauseVideo');
        }
    }

    function forgetLink() {
        checked = null;
        $('fileName').value = '';
        checkNumber++;
        player = null;
        playerTime = 0;
        stopAt = null;
        $('player').replaceChildren();
        $('trimOn').checked = false;
        $('trimBox').hidden = true;
        $('startTime').value = '';
        $('endTime').value = '';
        $('details').hidden = true;
        $('checking').hidden = true;
        $('downloadBtn').textContent = T.check;
        $('downloadBtn').disabled = false;
        formError('');
    }

    /* A link, or a bare address such as "youtube.com/watch?v=...". Anything else is words to search for. */
    function looksLikeLink(text) {
        return /https?:\/\/\S+/i.test(text) || /^[^\s/]+\.[a-z]{2,}([/:?#]\S*)?$/i.test(text);
    }

    function typedUrl() {
        const url = $('url').value.trim();
        if (!url || !looksLikeLink(url)) return '';
        // Shared text often has a title before the link
        const link = url.match(/https?:\/\/\S+/i);
        return link ? link[0] : 'https://' + url;
    }

    function formatLength(seconds) {
        const total = Math.round(seconds);
        const h = Math.floor(total / 3600);
        const m = Math.floor(total / 60) % 60;
        const s = String(total % 60).padStart(2, '0');
        return h ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
    }

    /* The list of results stays after one is chosen, so another can be picked without searching again */
    function dropSearch() {
        found = null;
        $('results').replaceChildren();
        $('resultsBox').hidden = true;
        $('backBtn').hidden = true;
    }

    function showResults() {
        const box = $('results');
        box.replaceChildren();
        $('resultsBox').hidden = false;
        $('backBtn').hidden = true;
        $('prevBtn').hidden = found.page === 0;
        $('moreBtn').hidden = !(found.page < found.pages.length - 1 || found.more);
        $('moreBtn').disabled = false;
        for (const item of found.pages[found.page]) {
            const row = document.createElement('li');
            const button = document.createElement('button');
            button.type = 'button';
            button.className = 'result';
            const picture = document.createElement('img');
            picture.alt = '';
            picture.referrerPolicy = 'no-referrer';
            picture.loading = 'lazy';
            picture.src = item.thumbnail;
            const what = document.createElement('div');
            const name = document.createElement('p');
            name.className = 'file-name';
            name.dir = 'auto';
            name.textContent = item.title;
            const meta = document.createElement('p');
            meta.className = 'muted';
            meta.dir = 'auto';
            meta.textContent = [item.channel, item.duration ? formatLength(item.duration) : ''].filter(Boolean).join(' · ');
            what.append(name, meta);
            button.append(picture, what);
            button.addEventListener('click', () => {
                $('url').value = item.url;
                checkLink(true);
            });
            row.append(button);
            box.append(row);
        }
    }

    // A new search, or with more = true the next results of the one on screen
    async function searchYoutube(query, more) {
        const number = checkNumber;
        const offset = more ? found.fetched : 0;
        $('checking').textContent = T.searching;
        $('checking').hidden = false;
        $('downloadBtn').disabled = true;
        $('moreBtn').disabled = true;
        formError('');
        let result;
        try {
            result = await api('/api/search', { query, offset }, 40000);
        } catch {
            if (number === checkNumber) connect();
            return;
        }
        if (number !== checkNumber) return;
        $('checking').hidden = true;
        $('downloadBtn').disabled = false;
        $('moreBtn').disabled = false;
        const { status, data } = result;
        if (status === 401 || status === 403) return connect();
        if (!data.success) return formError(T[data.code] || data.error || T.failed);
        const items = data.results || [];
        if (!more) found = { query, pages: [], page: 0, fetched: 0, more: false };
        const known = new Set(found.pages.flat().map(item => item.id));
        const fresh = items.filter(item => !known.has(item.id));
        found.fetched += items.length;
        found.more = Boolean(data.more) && items.length > 0;
        if (fresh.length) {
            found.pages.push(fresh);
            found.page = found.pages.length - 1;
        }
        if (!found.pages.length) return formError(T.no_results);
        showResults();
        window.scrollTo({ top: 0 });
    }

    async function checkLink(fromSearch) {
        forgetLink();
        if (fromSearch !== true) dropSearch();
        const typed = $('url').value.trim();
        if (!typed) return formError(T.no_url);
        const url = typedUrl();
        if (!url) return searchYoutube(typed, false);
        if (fromSearch === true) {
            $('resultsBox').hidden = true;
            $('backBtn').hidden = false;
        }
        const number = checkNumber;
        $('checking').textContent = T.checking;
        $('checking').hidden = false;
        $('downloadBtn').disabled = true;
        let result;
        try {
            result = await api('/api/inspect', { url }, 100000);
        } catch {
            if (number === checkNumber) connect();
            return;
        }
        if (number !== checkNumber) return;
        $('checking').hidden = true;
        $('downloadBtn').disabled = false;
        const { status, data } = result;
        if (status === 401 || status === 403) return connect();
        if (!data.success) return formError(T[data.code] || data.error || T.failed);

        checked = { url, info: data.info };
        const info = data.info;
        $('thumb').hidden = !info.thumbnail;
        if (info.thumbnail) $('thumb').src = info.thumbnail;
        $('title').textContent = info.title;
        $('fileName').value = info.title || '';
        $('length').textContent = info.duration ? formatTime(info.duration) : '';
        document.querySelector('[data-type="video"]').hidden = !info.has_video;
        document.querySelector('[data-type="audio"]').hidden = !info.has_video;
        $('details').hidden = false;
        $('limitedNote').hidden = !info.limited;
        $('downloadBtn').textContent = T.download;
        chooseType(info.has_video ? 'video' : 'image');
    }

    function formError(text) {
        $('formError').textContent = text;
        $('formError').hidden = !text;
    }

    async function startDownload(event) {
        event.preventDefault();
        if (!checked || checked.url !== typedUrl()) return checkLink();
        formError('');
        const request = { url: checked.url, media_type: mediaType, quality: $('quality').value };
        const wantedName = $('fileName').value.trim();
        if (wantedName) request.filename = wantedName;
        if (mediaType !== 'image' && $('trimOn').checked) {
            const start = parseTime($('startTime').value);
            const end = parseTime($('endTime').value);
            if (Number.isNaN(start) || Number.isNaN(end) || (end !== null && end <= (start || 0))) {
                return formError(T.bad_time);
            }
            request.start = start;
            request.end = end;
        }
        $('downloadBtn').disabled = true;
        try {
            const { status, data } = await api('/api/download', request);
            if (status === 401 || status === 403) return connect();
            if (!data.success) return formError(T[data.code] || T.failed);
            jobId = data.job_id;
            store('rubydown-job', jobId);
            const option = $('quality').selectedOptions[0];
            store('rubydown-job-meta', JSON.stringify({
                url: checked.url, name: wantedName || checked.info.title,
                kind: [T[mediaType] || mediaType, mediaType === 'image' ? '' : (option ? option.textContent : '')].filter(Boolean).join(' ')
            }));
            $('url').value = '';
            forgetLink();
            dropSearch();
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
        if (result && result.status === 403) {   // this phone was disconnected on the computer
            jobId = null;
            store('rubydown-job', null);
            return connect();
        }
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
            $('savedNote').hidden = false;
            if (savedJob !== current) {   // once per download, however often it is polled
                savedJob = current;
                const known = readHistory().some(item => item.id === current);   // the page was reopened
                let meta = {};
                try { meta = JSON.parse(stored('rubydown-job-meta') || '{}'); } catch { /* none */ }
                addHistory({ id: current, time: Date.now(), name: job.filename || meta.name || '', kind: meta.kind || '', url: meta.url || '' });
                if (!known) saveFile(computer + job.file);
            }
        } else if (job.status === 'error') {
            endJob(T[job.code] || job.error || T.failed);
        } else if (job.status === 'cancelled') {
            endJob(T.cancelled);
        } else {
            $('jobText').textContent = (T[job.status] || T.downloading) + ' ' + Math.round(job.progress || 0) + '%';
            pollTimer = setTimeout(poll, 1500);
        }
    }

    /* On opening, only a download that is still running is shown again. A finished one is already in
       the history, and one the computer forgot is not worth an error: the page just starts fresh. */
    async function resumeJob() {
        const current = jobId;
        let result = null;
        try {
            result = await api('/api/jobs/' + current);
        } catch { /* the connection may be slow: the job screen keeps trying */ }
        if (current !== jobId) return;
        if (result && result.status === 403) {   // this phone was disconnected on the computer
            jobId = null;
            store('rubydown-job', null);
            return connect();
        }
        const job = result && result.data && result.data.job;
        if (!result || (job && ['starting', 'downloading', 'processing'].includes(job.status))) {
            showJob();
            return poll();
        }
        reset();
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
        fillList($('savedSteps'), isIOS ? (standalone ? T.saved_ios_app : T.saved_ios) : T.saved_android);
        if (isIOS && standalone) {
            // Opens the file over the app, so there is always a way back
            $('saveBtn').target = '_blank';
            $('saveBtn').rel = 'noopener';
        }
        setUpInstall();

        forgetLink();
        document.querySelectorAll('[data-type]').forEach(b => b.addEventListener('click', () => chooseType(b.dataset.type)));
        $('quality').addEventListener('change', () => { warnAboutQuality(); showSize(); });
        ['startTime', 'endTime'].forEach(id => $(id).addEventListener('input', showSize));
        $('url').addEventListener('input', () => { forgetLink(); dropSearch(); });
        $('moreBtn').addEventListener('click', () => {
            if (!found) return;
            if (found.page < found.pages.length - 1) {   // already fetched: no new search
                found.page++;
                showResults();
                window.scrollTo({ top: 0 });
            } else {
                searchYoutube(found.query, true);
            }
        });
        $('prevBtn').addEventListener('click', () => {
            if (!found || found.page === 0) return;
            found.page--;
            showResults();
            window.scrollTo({ top: 0 });
        });
        $('backBtn').addEventListener('click', () => {
            forgetLink();
            if (found) { $('url').value = found.query; showResults(); }
        });
        // A pasted link is checked right away
        $('url').addEventListener('paste', () => setTimeout(checkLink));
        $('trimOn').addEventListener('change', () => {
            $('trimBox').hidden = !$('trimOn').checked;
            showPlayer(checked && checked.info.youtube_id);
            showSize();
        });
        window.addEventListener('message', onPlayerMessage);
        $('setStartBtn').addEventListener('click', () => { $('startTime').value = formatTime(playerTime); showSize(); });
        $('setEndBtn').addEventListener('click', () => { $('endTime').value = formatTime(playerTime); showSize(); });
        $('playRangeBtn').addEventListener('click', () => {
            const start = parseTime($('startTime').value) || 0;
            const end = parseTime($('endTime').value);
            stopAt = end > start ? end : null;
            playerCommand('seekTo', start, true);
            playerCommand('playVideo');
        });
        $('form').addEventListener('submit', startDownload);
        $('retryBtn').addEventListener('click', connect);
        $('codeForm').addEventListener('submit', event => {
            event.preventDefault();
            const code = $('pairCode').value.replace(/\D/g, '');
            if (code) askApproval(code);
        });
        // The sixth digit sends the code
        $('pairCode').addEventListener('input', () => {
            const code = $('pairCode').value.replace(/\D/g, '');
            if (code.length === 6) askApproval(code);
        });
        suggestName();
        $('againBtn').addEventListener('click', reset);
        $('clearHistoryBtn').addEventListener('click', () => { store(HISTORY_KEY, null); renderHistory(true); });
        $('cancelBtn').addEventListener('click', () => api(`/api/jobs/${jobId}/cancel`, {}).then(poll, poll));
        $('pasteBtn').addEventListener('click', async () => {
            try {
                $('url').value = await navigator.clipboard.readText();
                checkLink();
            } catch {
                $('url').focus();
            }
        });

        pair();
        window.addEventListener('hashchange', pair);
    }

    /* Android installs from a manifest, which starts at an address without the key; the installed app
       shares the browser's storage, so it still has it. An iPhone app has its own empty storage, so
       there is no manifest there and the icon keeps the whole address, key included. */
    function setUpInstall() {
        if (isIOS) return;
        const manifest = document.createElement('link');
        manifest.rel = 'manifest';
        manifest.href = 'manifest.webmanifest';
        document.head.append(manifest);

        let offer = null;
        window.addEventListener('beforeinstallprompt', event => {
            event.preventDefault();
            offer = event;
            $('installBtn').hidden = standalone;
        });
        $('installBtn').addEventListener('click', () => {
            $('installBtn').hidden = true;
            if (offer) offer.prompt();
            offer = null;
        });
        window.addEventListener('appinstalled', () => { $('installBtn').hidden = true; });
    }

    async function pair() {
        const fromAddress = location.hash.slice(1);
        // The link: the pairing key, a dot, and the computer's public key
        const isLink = value => /^[A-Za-z0-9_-]{43}\.[A-Za-z0-9_-]{87}$/.test(value || '');
        const known = isLink(stored('rubydown-key')) ? stored('rubydown-key') : null;
        let text = isLink(fromAddress) ? fromAddress : known;
        // A link from someone else must not silently switch the phone to their computer
        if (known && text !== known && !confirm(T.replace_pairing)) text = known;
        if (!text) {
            setConnection('');
            show('notPaired');
            return;
        }
        if (text !== stored('rubydown-key')) {
            // A different computer gets a different secret
            store('rubydown-job', null);
            if (known) store('rubydown-device', null);
        }
        store('rubydown-key', text);
        device = stored('rubydown-device') || '';
        if (!/^[A-Za-z0-9_-]{43}$/.test(device)) {
            device = toBase64Url(crypto.getRandomValues(new Uint8Array(32)));
            store('rubydown-device', device);
        }
        // Keep the key in the address, so a home screen icon includes it
        if (fromAddress !== text) history.replaceState(null, '', '#' + text);
        const [keyText, publicText] = text.split('.');
        key = fromBase64Url(keyText);
        try {
            computerKey = await crypto.subtle.importKey('raw', fromBase64Url(publicText),
                { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']);
        } catch {
            setConnection('');
            return show('notPaired');
        }
        token = toBase64Url(await derive('api'));
        $('homeHelp').hidden = standalone;
        connect();
    }

    init();
})();
