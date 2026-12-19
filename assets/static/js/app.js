// RubyDown Client-Side Application
let ytPlayer = null;
let ytPlayerReady = false;
let playerUpdateInterval = null;
let currentMediaInfo = null;
let activeTab = 'video';
let selectedVideoQuality = 'best';
let selectedAudioQuality = 'mp3_320';
let currentJobId = null;
let progressPollInterval = null;
let lastDownloadedFilename = null;
let lastDownloadedFolder = null;
let rangePreviewInterval = null;
let customTargetDir = null;
let appConfig = null;

// Utility: format seconds (float) to HH:MM:SS:MS (hundredths of a second)
function formatSecondsToHHMMSSMS(totalSeconds) {
    if (isNaN(totalSeconds) || totalSeconds < 0) totalSeconds = 0;
    
    const totalHundredths = Math.round(totalSeconds * 100);
    const hundredths = totalHundredths % 100;
    const totalSecs = Math.floor(totalHundredths / 100);
    const seconds = totalSecs % 60;
    const minutes = Math.floor(totalSecs / 60) % 60;
    const hours = Math.floor(totalSecs / 3600);
    
    return (
        String(hours).padStart(2, '0') + ':' +
        String(minutes).padStart(2, '0') + ':' +
        String(seconds).padStart(2, '0') + ':' +
        String(hundredths).padStart(2, '0')
    );
}

// Utility: parse HH:MM:SS:MS or seconds string to float seconds
function parseTimeToSeconds(timeStr) {
    if (!timeStr || !timeStr.trim()) return 0;
    const cleanStr = timeStr.trim();
    if (!isNaN(cleanStr)) return Math.max(0, parseFloat(cleanStr));
    
    // With colons a dot is the decimal point of the seconds; with dots only they separate
    const parts = (cleanStr.includes(':') ? cleanStr : cleanStr.replace(/\./g, ':')).split(':').map(p => p.trim());
    if (parts.length === 4) {
        const h = parseInt(parts[0], 10) || 0;
        const m = parseInt(parts[1], 10) || 0;
        const s = parseInt(parts[2], 10) || 0;
        const msStr = parts[3];
        const isMs3 = msStr.length >= 3;
        const ms = (parseFloat(msStr) || 0) / (isMs3 ? 1000 : 100);
        return Math.max(0, h * 3600 + m * 60 + s + ms);
    } else if (parts.length === 3) {
        // hours:minutes:seconds
        const h = parseInt(parts[0], 10) || 0;
        const m = parseInt(parts[1], 10) || 0;
        return Math.max(0, h * 3600 + m * 60 + (parseFloat(parts[2]) || 0));
    } else if (parts.length === 2) {
        // minutes:seconds
        const m = parseInt(parts[0], 10) || 0;
        return Math.max(0, m * 60 + (parseFloat(parts[1]) || 0));
    }
    return 0;
}

// File names and server messages are untrusted text: escape them before using innerHTML
function escapeHtml(value) {
    return String(value ?? '').replace(/[&<>"']/g, c => (
        { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]
    ));
}

// YouTube API initialization
window.onYouTubeIframeAPIReady = function() {
    console.log("YouTube Iframe API is ready.");
};

document.addEventListener('DOMContentLoaded', () => {
    const urlInput = document.getElementById('urlInput');
    const inspectBtn = document.getElementById('inspectBtn');
    const pasteBtn = document.getElementById('pasteBtn');
    const clearBtn = document.getElementById('clearBtn');
    const openFolderBtn = document.getElementById('openFolderBtn');
    const refreshHistoryBtn = document.getElementById('refreshHistoryBtn');

    // Settings elements
    const openSettingsBtn = document.getElementById('openSettingsBtn');
    const closeSettingsBtn = document.getElementById('closeSettingsBtn');
    const settingsModal = document.getElementById('settingsModal');
    const browseDefaultFolderBtn = document.getElementById('browseDefaultFolderBtn');
    const updateAllBtn = document.getElementById('updateAllBtn');

    // Custom Target Dir Button
    const changeTargetDirBtn = document.getElementById('changeTargetDirBtn');

    document.getElementById('updateNowBtn').addEventListener('click', (e) => {
        installUpdate(document.getElementById('settingsUpdateFeedback'), e.currentTarget);
    });

    // Load initial app config & history
    loadAppConfig();
    checkForUpdate();
    loadHistory();

    // Input handlers
    urlInput.addEventListener('input', () => {
        clearBtn.style.display = urlInput.value ? 'inline-flex' : 'none';
    });

    clearBtn.addEventListener('click', () => {
        urlInput.value = '';
        clearBtn.style.display = 'none';
        urlInput.focus();
    });

    pasteBtn.addEventListener('click', async () => {
        try {
            const text = await navigator.clipboard.readText();
            if (text) {
                urlInput.value = text.trim();
                clearBtn.style.display = 'inline-flex';
                inspectUrl();
            }
        } catch (e) {
            urlInput.focus();
        }
    });

    urlInput.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') {
            inspectUrl();
        }
    });

    inspectBtn.addEventListener('click', () => inspectUrl());
    document.getElementById('backToResults').addEventListener('click', () => {
        document.getElementById('mediaDetailsCard').style.display = 'none';
        hideError();
        if (searchState) {
            urlInput.value = searchState.query;
            clearBtn.style.display = 'inline-flex';
            showSearchResults();
        }
    });

    // Open Folder
    openFolderBtn.addEventListener('click', () => openFolder(null, null));
    document.getElementById('openFolderFromModalBtn').addEventListener('click', () => {
        openFolder(lastDownloadedFilename, lastDownloadedFolder);
    });
    document.getElementById('playFileBtn').addEventListener('click', () => {
        fetch('/api/open-file', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ filename: lastDownloadedFilename, folder: lastDownloadedFolder })
        }).catch(e => console.error('Error opening file:', e));
    });
    refreshHistoryBtn.addEventListener('click', loadHistory);

    // Settings Modal
    openSettingsBtn.addEventListener('click', () => {
        settingsModal.style.display = 'flex';
        loadAppConfig();
        checkForUpdate();
    });
    closeSettingsBtn.addEventListener('click', () => {
        settingsModal.style.display = 'none';
    });
    settingsModal.addEventListener('click', (e) => {
        if (e.target === settingsModal) settingsModal.style.display = 'none';
    });

    // Browse Default Folder in Settings
    browseDefaultFolderBtn.addEventListener('click', async () => {
        try {
            const res = await fetch('/api/select-folder', { method: 'POST' });
            const data = await res.json();
            if (data.success && data.selected_folder) {
                // Offer to take the earlier downloads along
                let moveOld = false;
                try {
                    const current = await (await fetch('/api/config')).json();
                    const oldDir = current.config && current.config.default_download_dir;
                    if (oldDir && oldDir.toLowerCase() !== data.selected_folder.toLowerCase()) {
                        moveOld = confirm(t('move_old_downloads_q'));
                    }
                } catch (e) { /* ask nothing */ }
                const saved = await (await fetch('/api/config', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ default_download_dir: data.selected_folder, move_old_downloads: moveOld })
                })).json();
                if (moveOld && saved.moved) showToast(t('move_old_downloads_done').replace('{n}', saved.moved));
                loadAppConfig();
            }
        } catch (e) {
            console.error('Folder selection error:', e);
        }
    });

    // Change target folder for specific download
    changeTargetDirBtn.addEventListener('click', async () => {
        try {
            const res = await fetch('/api/select-folder', { method: 'POST' });
            const data = await res.json();
            if (data.success && data.selected_folder) {
                customTargetDir = data.selected_folder;
                updateCurrentDestLabel();
            }
        } catch (e) {
            console.error('Custom folder selection error:', e);
        }
    });

    // Reset target folder to default
    const resetTargetDirBtn = document.getElementById('resetTargetDirBtn');
    if (resetTargetDirBtn) {
        resetTargetDirBtn.addEventListener('click', () => {
            customTargetDir = null;
            updateCurrentDestLabel();
        });
    }

    // Unified Update Button ("עדכון")
    updateAllBtn.addEventListener('click', handleUnifiedUpdate);

    // Tab switching
    document.querySelectorAll('.tab-btn').forEach(btn => {
        btn.addEventListener('click', () => {
            document.querySelectorAll('.tab-btn').forEach(b => b.classList.remove('active'));
            btn.classList.add('active');
            activeTab = btn.dataset.type;
            updateTabVisibility();
            updateCurrentDestLabel();
        });
    });

    // Trimming toggle
    const trimToggle = document.getElementById('trimToggle');
    const trimInputsRow = document.getElementById('trimInputsRow');
    trimToggle.addEventListener('change', () => {
        trimInputsRow.style.display = trimToggle.checked ? 'flex' : 'none';
        updateDurationSummary();
    });

    // Sync from Player buttons
    document.getElementById('setStartFromPlayerBtn').addEventListener('click', () => setTimeFromPlayer('start'));
    document.getElementById('setEndFromPlayerBtn').addEventListener('click', () => setTimeFromPlayer('end'));
    const toggleNativeBtn = document.getElementById('toggleNativePlayerBtn');
    if (toggleNativeBtn) {
        toggleNativeBtn.addEventListener('click', () => {
            const ytContainer = document.getElementById('ytPlayerContainer');
            const html5Video = document.getElementById('html5VideoPlayer');
            const urlInput = document.getElementById('urlInput');

            if (html5Video && html5Video.style.display === 'block') {
                html5Video.pause();
                html5Video.style.display = 'none';
                ytContainer.style.display = 'block';
                toggleNativeBtn.innerHTML = '<i class="fa-solid fa-play"></i> <span>' + (typeof t === 'function' ? t('native_player_btn') : 'נגן ישיר (HTML5)') + '</span>';
            } else {
                loadNativeVideoPreview(urlInput ? urlInput.value.trim() : '');
            }
        });
    }
    document.getElementById('quickSetStart').addEventListener('click', () => setTimeFromPlayer('start'));
    document.getElementById('quickSetEnd').addEventListener('click', () => setTimeFromPlayer('end'));

    // Nudge buttons
    document.querySelectorAll('.nudge-btn').forEach(btn => {
        btn.addEventListener('click', () => {
            const target = btn.dataset.target;
            const delta = parseFloat(btn.dataset.delta);
            nudgeTime(target, delta);
        });
    });

    // Time input direct change
    const startInput = document.getElementById('startTimeInput');
    const endInput = document.getElementById('endTimeInput');
    startInput.addEventListener('input', updateDurationSummary);
    endInput.addEventListener('input', updateDurationSummary);

    // Range preview testing (Loop)
    document.getElementById('previewRangeBtn').addEventListener('click', playSelectedRange);
    document.getElementById('stopRangeBtn').addEventListener('click', stopRangePreview);

    // Cancel download
    document.getElementById('cancelDownloadBtn').addEventListener('click', cancelDownload);

    // Download action
    document.getElementById('startDownloadBtn').addEventListener('click', startDownload);

    // Language setting
    const langSelect = document.getElementById('langSelect');
    if (langSelect) {
        langSelect.addEventListener('change', async () => {
            const selectedLang = langSelect.value;
            if (typeof applyI18n === 'function') {
                applyI18n(selectedLang);
            }
            updateCurrentDestLabel();
            try {
                await fetch('/api/config', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ language: selectedLang })
                });
                showToast(t('toast_lang_saved'));
            } catch (err) {
                console.error('Error saving language:', err);
            }
        });
    }

    // Hotkey & Autostart settings
    const hotkeyToggle = document.getElementById('hotkeyToggle');
    const autostartToggle = document.getElementById('autostartToggle');
    const hotkeySelect = document.getElementById('hotkeySelect');
    const hotkeySelectWrapper = document.getElementById('hotkeySelectWrapper');

    if (hotkeyToggle && hotkeySelect) {
        async function saveHotkeyConfig() {
            try {
                await fetch('/api/config', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({
                        hotkey_enabled: hotkeyToggle.checked,
                        hotkey: hotkeySelect.value,
                        autostart_enabled: autostartToggle ? autostartToggle.checked : true
                    })
                });
                hotkeySelect.disabled = !hotkeyToggle.checked;
                if (autostartToggle) autostartToggle.disabled = !hotkeyToggle.checked;
                if (hotkeySelectWrapper) {
                    hotkeySelectWrapper.style.opacity = hotkeyToggle.checked ? '1' : '0.5';
                }
                showToast(t('toast_hotkey_saved'));
            } catch (err) {
                console.error('Error saving hotkey settings:', err);
            }
        }

        hotkeyToggle.addEventListener('change', saveHotkeyConfig);
        hotkeySelect.addEventListener('change', saveHotkeyConfig);
        if (autostartToggle) autostartToggle.addEventListener('change', saveHotkeyConfig);
    }

    // Complete exit button
    const installEnginesBtn = document.getElementById('installEnginesBtn');
        if (installEnginesBtn) {
            installEnginesBtn.addEventListener('click', startDependencyInstallation);
        }

        const exitAppBtn = document.getElementById('exitAppBtn');
    if (exitAppBtn) {
        exitAppBtn.addEventListener('click', async () => {
            if (confirm(t('exit_confirm_msg'))) {
                try {
                    await fetch('/api/exit-app', { method: 'POST' });
                } catch (e) {}
                window.close();
            }
        });
    }
});

// Load Config from server
async function loadAppConfig() {
    try {
        const res = await fetch('/api/config');
        const data = await res.json();
        if (data.success && data.config) {
            appConfig = data.config;
            const defaultDir = appConfig.default_download_dir;
            document.getElementById('defaultFolderInput').value = defaultDir;

            // Set language selector & apply translations
            const langSelect = document.getElementById('langSelect');
            const userLang = appConfig.language || 'he';
            if (langSelect) {
                langSelect.value = userLang;
            }
            if (typeof applyI18n === 'function') {
                applyI18n(userLang);
            }
            
            // Set current destination label based on current active tab and overrides
            updateCurrentDestLabel();

            // Update Engine Status badges if present
            if (data.engines) {
                const ytBadge = document.getElementById('ytStatusBadge');
                const ffmpegBadge = document.getElementById('ffmpegStatusBadge');
                
                const getSourceLabel = (eng) => {
                    if (!eng.found) return t('engine_missing');
                    if (eng.source.includes('System') || eng.source.includes('מערכתי')) return t('engine_system');
                    return t('engine_isolated');
                };

                ytBadge.textContent = getSourceLabel(data.engines.yt_dlp);
                ytBadge.className = 'badge ' + (data.engines.yt_dlp.found ? 'badge-cyan' : 'badge-error');
                
                ffmpegBadge.textContent = getSourceLabel(data.engines.ffmpeg);
                ffmpegBadge.className = 'badge ' + (data.engines.ffmpeg.found ? 'badge-cyan' : 'badge-error');

                const hasMissingEngines = !data.engines.yt_dlp.found || !data.engines.ffmpeg.found;
                const installContainer = document.getElementById('engineInstallContainer');
                if (installContainer) {
                    if (hasMissingEngines) {
                        installContainer.style.display = 'block';
                        checkDependencyInstallationStatus();
                    } else {
                        installContainer.style.display = 'none';
                    }
                }
            }

            // Hotkey settings populate
            const hotkeyToggle = document.getElementById('hotkeyToggle');
            const autostartToggle = document.getElementById('autostartToggle');
            const hotkeySelect = document.getElementById('hotkeySelect');
            const hotkeySelectWrapper = document.getElementById('hotkeySelectWrapper');
            if (hotkeyToggle && hotkeySelect) {
                hotkeyToggle.checked = (appConfig.hotkey_enabled !== false);
                if (autostartToggle) {
                    autostartToggle.checked = (appConfig.autostart_enabled !== false);
                    autostartToggle.disabled = !hotkeyToggle.checked;
                }
                hotkeySelect.value = appConfig.hotkey || 'Ctrl+Alt+R';
                hotkeySelect.disabled = !hotkeyToggle.checked;
                if (hotkeySelectWrapper) {
                    hotkeySelectWrapper.style.opacity = hotkeyToggle.checked ? '1' : '0.5';
                }
            }
        }
    } catch (e) {
        console.error('Error loading config:', e);
    }
}

// A newer version only marks the settings button; the details are inside the settings.
// Also called by the app every time its window is opened again.
async function checkForUpdate() {
    try {
        const data = await (await fetch('/api/update/check')).json();
        document.getElementById('openSettingsBtn').classList.toggle('has-update', data.has_update);
        document.getElementById('settingsUpdateRow').style.display = data.has_update ? 'flex' : 'none';
        if (!data.has_update) return;
        document.getElementById('settingsUpdateVersion').textContent = `v${data.latest}`;
        const link = document.getElementById('updateDownloadLink');
        document.getElementById('updateNowBtn').style.display = data.can_auto_install ? '' : 'none';
        link.style.display = data.can_auto_install ? 'none' : '';
        link.href = data.url;
    } catch (e) {
        console.error('Error checking for updates:', e);
    }
}
window.checkForUpdate = checkForUpdate;

// Update Current Destination Label (handles subfolders for video/audio/image or custom folder)
function updateCurrentDestLabel() {
    const label = document.getElementById('currentDestFolderLabel');
    const resetBtn = document.getElementById('resetTargetDirBtn');
    if (!label) return;

    if (customTargetDir) {
        label.textContent = customTargetDir;
        label.title = customTargetDir;
        if (resetBtn) resetBtn.style.display = 'inline-flex';
    } else {
        if (resetBtn) resetBtn.style.display = 'none';
        const defaultDir = appConfig ? appConfig.default_download_dir : '';
        let subfolder = t('subfolder_video');
        if (activeTab === 'audio') subfolder = t('subfolder_music');
        else if (activeTab === 'image') subfolder = t('subfolder_images');
        
        const separator = defaultDir && defaultDir.startsWith('/') ? '/' : '\\';
        const fullPath = defaultDir ? `${defaultDir}${separator}${subfolder}` : subfolder;
        label.textContent = fullPath;
        label.title = fullPath;
    }
}

// Unified Update Handler ("עדכון")
async function handleUnifiedUpdate() {
    const btn = document.getElementById('updateAllBtn');
    const btnText = document.getElementById('updateAllBtnText');
    const feedback = document.getElementById('updateFeedback');

    btn.disabled = true;
    btnText.textContent = 'מעדכן...';
    feedback.style.display = 'block';
    feedback.innerHTML = '<i class="fa-solid fa-spinner fa-spin"></i> מריץ בדיקת עדכונים עבור מנוע ההורדות והתוכנה...';

    try {
        const res = await fetch('/api/update-all', { method: 'POST' });
        const data = await res.json();
        btn.disabled = false;
        btnText.textContent = 'עדכון';

        if (data.success && data.results) {
            const r = data.results;
            if (r.all_up_to_date) {
                feedback.innerHTML = `
                    <div class="update-all-clean">
                        <i class="fa-solid fa-circle-check"></i>
                        <span>${t('all_components_updated')}</span>
                    </div>
                `;
            } else {
                let html = '<div class="update-items-list">';
                if (r.rubydown_status === 'has_update') {
                    html += `
                        <div class="update-item-card">
                            <div>
                                <strong><i class="fa-solid fa-gift"></i> RubyDown:</strong> ${t('update_available')} (v${escapeHtml(r.rubydown_latest)})
                            </div>
                            ${r.can_auto_install ? `
                            <button type="button" class="btn btn-sm btn-primary" onclick="installUpdate(document.getElementById('updateFeedback'), this)">
                                <i class="fa-solid fa-download"></i> ${t('install_update')}
                            </button>` : `
                            <a href="${escapeHtml(r.rubydown_url)}" target="_blank" rel="noopener" class="btn btn-sm btn-primary">
                                <i class="fa-solid fa-download"></i> ${t('download_update')}
                            </a>`}
                        </div>
                    `;
                }
                if (r.yt_dlp_status === 'error') {
                    html += `
                        <div class="update-item-card">
                            <div>
                                <strong><i class="fa-solid fa-bolt"></i> yt-dlp:</strong> ${escapeHtml(r.yt_dlp_msg)}
                            </div>
                            <button type="button" class="btn btn-sm btn-outline" onclick="handleUnifiedUpdate()">
                                <i class="fa-solid fa-arrows-rotate"></i> ${t('update_btn')}
                            </button>
                        </div>
                    `;
                }
                if (r.ffmpeg_status === 'missing') {
                    html += `
                        <div class="update-item-card">
                            <div>
                                <strong><i class="fa-solid fa-film"></i> FFmpeg:</strong> ${t('engine_missing')}
                            </div>
                        </div>
                    `;
                }
                html += '</div>';
                feedback.innerHTML = html;
            }
            loadAppConfig();
        } else {
            feedback.textContent = 'שגיאה בעדכון.';
        }
    } catch (e) {
        btn.disabled = false;
        btnText.textContent = 'עדכון';
        feedback.textContent = 'שגיאת תקשורת: ' + e.message;
    }
}

// Download the new version, install it and restart (installed app only)
async function installUpdate(feedback, button) {
    const show = (icon, text) => {
        feedback.style.display = 'block';
        feedback.innerHTML = `<i class="fa-solid ${icon}"></i> ${escapeHtml(text)}`;
    };
    const fail = (reason) => {
        show('fa-circle-xmark', `${t('update_failed')} ${reason || ''}`);
        button.disabled = false;
    };
    button.disabled = true;

    try {
        const res = await fetch('/api/update/install', { method: 'POST' });
        const data = await res.json();
        if (!data.success) {
            fail(data.error);
            return;
        }
    } catch (e) {
        fail(e.message);
        return;
    }

    show('fa-spinner fa-spin', `${t('update_downloading')} 0%`);
    const timer = setInterval(async () => {
        try {
            const state = await (await fetch('/api/update/status')).json();
            if (state.status === 'downloading') {
                show('fa-spinner fa-spin', `${t('update_downloading')} ${state.percent}%`);
            } else if (state.status === 'installing') {
                clearInterval(timer);
                show('fa-spinner fa-spin', t('update_installing'));
            } else if (state.status === 'error') {
                clearInterval(timer);
                fail(state.error);
            }
        } catch (e) {
            // the app closed in order to install
            clearInterval(timer);
            show('fa-spinner fa-spin', t('update_installing'));
        }
    }, 500);
}

// Text that is not a link is searched on YouTube
function looksLikeLink(text) {
    return /^[a-z][a-z0-9+.-]*:\/\//i.test(text) || /^[^\s/]+\.[a-z]{2,}([/:?#]\S*)?$/i.test(text);
}

function formatResultLength(seconds) {
    const total = Math.round(seconds);
    const h = Math.floor(total / 3600);
    const m = Math.floor(total / 60) % 60;
    const s = String(total % 60).padStart(2, '0');
    return h ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
}

// The YouTube search on screen: { query, pages, page, fetched, more }. The list stays after a result is chosen.
let searchState = null;

function dropSearch() {
    searchState = null;
    document.getElementById('searchResults').replaceChildren();
    document.getElementById('searchResults').style.display = 'none';
    document.getElementById('backToResults').style.display = 'none';
}

function showSearchResults() {
    const box = document.getElementById('searchResults');
    box.replaceChildren();
    document.getElementById('backToResults').style.display = 'none';
    for (const item of searchState.pages[searchState.page]) {
        const row = document.createElement('button');
        row.type = 'button';
        row.className = 'search-result';
        const picture = document.createElement('img');
        picture.alt = '';
        picture.referrerPolicy = 'no-referrer';
        picture.loading = 'lazy';
        picture.src = item.thumbnail;
        const info = document.createElement('div');
        const name = document.createElement('p');
        name.className = 'search-result-title';
        name.dir = 'auto';
        name.textContent = item.title;
        const meta = document.createElement('p');
        meta.className = 'search-result-meta';
        meta.dir = 'auto';
        meta.textContent = [item.channel, item.duration ? formatResultLength(item.duration) : ''].filter(Boolean).join(' · ');
        info.append(name, meta);
        row.append(picture, info);
        row.addEventListener('click', () => {
            const input = document.getElementById('urlInput');
            input.value = item.url;
            input.dispatchEvent(new Event('input'));
            inspectUrl(true);
        });
        box.append(row);
    }
    const pager = document.createElement('div');
    pager.className = 'search-pager';
    if (searchState.page > 0) {
        const prev = document.createElement('button');
        prev.type = 'button';
        prev.className = 'btn btn-secondary';
        prev.textContent = t('search_prev');
        prev.addEventListener('click', () => {
            searchState.page--;
            showSearchResults();
        });
        pager.append(prev);
    }
    if (searchState.page < searchState.pages.length - 1 || searchState.more) {
        const next = document.createElement('button');
        next.type = 'button';
        next.className = 'btn btn-secondary';
        next.textContent = t('search_more');
        next.addEventListener('click', () => {
            if (searchState.page < searchState.pages.length - 1) {   // already fetched: no new search
                searchState.page++;
                showSearchResults();
            } else {
                searchYoutube(searchState.query, true);
            }
        });
        pager.append(next);
    }
    if (pager.childElementCount) box.append(pager);
    box.style.display = 'flex';
}

// A new search, or with more = true the next results of the one on screen
async function searchYoutube(query, more) {
    const offset = more ? searchState.fetched : 0;
    hideError();
    document.getElementById('loadingText').textContent = t('search_loading');
    showLoading(true);
    try {
        const response = await fetch('/api/search', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ query, offset })
        });
        const data = await response.json();
        showLoading(false);
        if (!data.success) {
            showError(data.error || t('error_default'));
            return;
        }
        const items = data.results || [];
        if (!more) searchState = { query, pages: [], page: 0, fetched: 0, more: false };
        const known = new Set(searchState.pages.flat().map(item => item.id));
        const fresh = items.filter(item => !known.has(item.id));
        searchState.fetched += items.length;
        searchState.more = Boolean(data.more) && items.length > 0;
        if (fresh.length) {
            searchState.pages.push(fresh);
            searchState.page = searchState.pages.length - 1;
        }
        if (!searchState.pages.length) {
            showError(t('search_none'));
            return;
        }
        showSearchResults();
    } catch (err) {
        showLoading(false);
        showError('שגיאת תקשורת עם השרת: ' + err.message);
    }
}

// Inspect URL
async function inspectUrl(fromSearch) {
    const urlInput = document.getElementById('urlInput');
    const url = urlInput.value.trim();
    if (!url) {
        showError('נא להדביק קישור תקף.');
        return;
    }

    hideError();
    document.getElementById('mediaDetailsCard').style.display = 'none';
    document.getElementById('progressModal').style.display = 'none';
    if (fromSearch === true) {
        document.getElementById('searchResults').style.display = 'none';
        document.getElementById('backToResults').style.display = 'inline-flex';
    } else {
        dropSearch();
    }
    if (!looksLikeLink(url)) {
        return searchYoutube(url, false);
    }
    document.getElementById('loadingText').textContent = t('loading_text');
    showLoading(true);

    try {
        const response = await fetch('/api/inspect', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ url })
        });

        const data = await response.json();
        showLoading(false);

        if (!data.success) {
            showError(data.error || 'נכשל בשליפת מידע מהקישור.');
            return;
        }

        currentMediaInfo = data;
        renderMediaDetails(data);
    } catch (err) {
        showLoading(false);
        showError('שגיאת תקשורת עם השרת: ' + err.message);
    }
}

// Render Media details
function renderMediaDetails(info) {
    document.getElementById('mediaTitle').textContent = info.title;
    document.getElementById('durationText').textContent = info.duration_formatted || '00:00:00:00';
    document.getElementById('platformText').textContent = info.extractor || (info.is_youtube ? 'YouTube' : 'Web Media');

    // Custom filename: keep empty by default, display original title in placeholder
    const customFileNameInput = document.getElementById('customFileNameInput');
    if (customFileNameInput) {
        customFileNameInput.value = '';
        const defaultName = info.title ? `ברירת מחדל: ${info.title}` : 'ברירת מחדל: שם המדיה המקורי';
        customFileNameInput.placeholder = defaultName;
        customFileNameInput.title = defaultName;
    }

    const tabVideoBtn = document.getElementById('tabVideoBtn');
    const tabAudioBtn = document.getElementById('tabAudioBtn');
    const tabImageBtn = document.getElementById('tabImageBtn');
    const mediaTypeBadge = document.getElementById('mediaTypeBadge');
    const durationBadge = document.getElementById('durationBadge');

    // Direct Image Handling
    const isImageOnly = info.is_direct_image || info.is_image;
    if (isImageOnly) {
        tabVideoBtn.style.display = 'none';
        tabAudioBtn.style.display = 'none';
        tabImageBtn.style.display = 'inline-flex';
        mediaTypeBadge.style.display = 'inline-flex';
        durationBadge.style.display = 'none';
        tabImageBtn.click();
    } else {
        tabVideoBtn.style.display = 'inline-flex';
        tabAudioBtn.style.display = 'inline-flex';
        tabImageBtn.style.display = 'inline-flex';
        mediaTypeBadge.style.display = 'none';
        durationBadge.style.display = 'inline-flex';
        tabVideoBtn.click();
    }

    // End time default = total duration
    document.getElementById('startTimeInput').value = '00:00:00:00';
    document.getElementById('endTimeInput').value = info.duration_formatted || '00:00:00:00';
    updateDurationSummary();

    // Setup Video Resolutions Pills
    const videoPills = document.getElementById('videoResolutionsList');
    videoPills.innerHTML = '';
    
    const bestPill = createPill(t('auto_best'), t('auto_best_desc'), 'best', true, 'video');
    videoPills.appendChild(bestPill);
    selectedVideoQuality = 'best';

    if (info.video_resolutions && info.video_resolutions.length > 0) {
        info.video_resolutions.forEach(res => {
            const pill = createPill(res.label, `${res.height}p Video`, String(res.height), false, 'video');
            videoPills.appendChild(pill);
        });
    }

    // Setup Audio Formats Pills
    const audioPills = document.getElementById('audioFormatsList');
    audioPills.innerHTML = '';
    if (info.audio_formats && info.audio_formats.length > 0) {
        info.audio_formats.forEach((af, idx) => {
            const isDefault = idx === 0;
            const pill = createPill(af.label, af.ext.toUpperCase(), af.id, isDefault, 'audio');
            audioPills.appendChild(pill);
            if (isDefault) selectedAudioQuality = af.id;
        });
    }

    // Setup Preview Player
    setupPreview(info);

    // Show Card
    document.getElementById('mediaDetailsCard').style.display = 'block';
    document.getElementById('mediaDetailsCard').scrollIntoView({ behavior: 'smooth' });
}

// Setup Player Preview
function setupPreview(info) {
    const playerWrapper = document.getElementById('playerWrapper');
    const imagePreviewWrapper = document.getElementById('imagePreviewWrapper');
    const ytContainer = document.getElementById('ytPlayerContainer');
    const html5Video = document.getElementById('html5VideoPlayer');
    const imageElement = document.getElementById('imagePreviewElement');
    const syncBar = document.getElementById('playerControlSync');
    const toggleNativeBtn = document.getElementById('toggleNativePlayerBtn');

    // Reset previous
    if (playerUpdateInterval) {
        clearInterval(playerUpdateInterval);
        playerUpdateInterval = null;
    }
    if (ytPlayer && ytPlayer.destroy) {
        try { ytPlayer.destroy(); } catch (e) {}
        ytPlayer = null;
    }
    ytContainer.innerHTML = '';
    ytContainer.style.display = 'block';
    html5Video.style.display = 'none';
    try { html5Video.pause(); } catch (e) {}
    html5Video.src = '';

    if (toggleNativeBtn) {
        toggleNativeBtn.style.display = 'none';
        toggleNativeBtn.innerHTML = '<i class="fa-solid fa-play"></i> <span>' + (typeof t === 'function' ? t('native_player_btn') : 'נגן ישיר (HTML5)') + '</span>';
    }

    // window.YT is missing when youtube.com could not be reached; fall back to the thumbnail
    if (info.is_youtube && info.video_id && window.YT && window.YT.Player) {
        playerWrapper.style.display = 'block';
        imagePreviewWrapper.style.display = 'none';
        syncBar.style.display = 'flex';
        if (toggleNativeBtn) toggleNativeBtn.style.display = 'inline-flex';

        const tempDiv = document.createElement('div');
        tempDiv.id = 'yt-active-iframe';
        ytContainer.appendChild(tempDiv);

        ytPlayer = new YT.Player('yt-active-iframe', {
            host: 'https://www.youtube-nocookie.com',
            videoId: info.video_id,
            playerVars: {
                playsinline: 1,
                rel: 0,
                modestbranding: 1,
                origin: window.location.origin,
                enablejsapi: 1
            },
            events: {
                onReady: () => {
                    ytPlayerReady = true;
                    startTimeTicker();
                },
                onError: (event) => {
                    console.warn("YouTube iframe error code:", event.data, "- loading direct HTML5 stream fallback");
                    const urlInput = document.getElementById('urlInput');
                    loadNativeVideoPreview(urlInput ? urlInput.value.trim() : '');
                }
            }
        });

    } else if (info.thumbnail) {
        playerWrapper.style.display = 'none';
        imagePreviewWrapper.style.display = 'flex';
        syncBar.style.display = 'none';
        imageElement.src = info.thumbnail;
    } else {
        playerWrapper.style.display = 'none';
        imagePreviewWrapper.style.display = 'none';
        syncBar.style.display = 'none';
    }
}


// Fallback Native Video Player Stream Loader
async function loadNativeVideoPreview(videoUrl) {
    if (!videoUrl) return;
    const ytContainer = document.getElementById('ytPlayerContainer');
    const html5Video = document.getElementById('html5VideoPlayer');
    const toggleNativeBtn = document.getElementById('toggleNativePlayerBtn');

    if (ytPlayer && ytPlayer.pauseVideo) {
        try { ytPlayer.pauseVideo(); } catch (e) {}
    }

    try {
        const res = await fetch('/api/stream-preview', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ url: videoUrl })
        });
        const data = await res.json();
        if (data.success && data.stream_url) {
            ytContainer.style.display = 'none';
            html5Video.style.display = 'block';
            html5Video.src = data.stream_url;
            html5Video.load();
            html5Video.play().catch(() => {});
            startTimeTicker();
            if (toggleNativeBtn) {
                toggleNativeBtn.innerHTML = '<i class="fa-brands fa-youtube"></i> <span>' + (typeof t === 'function' ? t('yt_player_btn') : 'חזרה לנגן יוטיוב') + '</span>';
            }
        } else {
            console.warn('Native video stream unavailable:', data.error);
        }
    } catch (e) {
        console.error('Error fetching stream preview:', e);
    }
}
// Read player position ticker
function startTimeTicker() {
    if (playerUpdateInterval) clearInterval(playerUpdateInterval);

    playerUpdateInterval = setInterval(() => {
        const html5 = document.getElementById('html5VideoPlayer');
        if (html5 && html5.style.display !== 'none') {
            document.getElementById('livePlayerTime').textContent = formatSecondsToHHMMSSMS(html5.currentTime || 0);
        } else if (ytPlayer && ytPlayer.getCurrentTime) {
            try {
                const cur = ytPlayer.getCurrentTime();
                document.getElementById('livePlayerTime').textContent = formatSecondsToHHMMSSMS(cur);
            } catch (e) {}
        }
    }, 50);
}

// Set time from player position
function setTimeFromPlayer(target) {
    let curTime = 0;
    const html5 = document.getElementById('html5VideoPlayer');
    if (html5 && html5.style.display !== 'none') {
        curTime = html5.currentTime || 0;
    } else if (ytPlayer && ytPlayer.getCurrentTime) {
        try { curTime = ytPlayer.getCurrentTime(); } catch (e) {}
    }

    const formatted = formatSecondsToHHMMSSMS(curTime);
    if (target === 'start') {
        document.getElementById('startTimeInput').value = formatted;
    } else {
        document.getElementById('endTimeInput').value = formatted;
    }
    
    const trimToggle = document.getElementById('trimToggle');
    if (!trimToggle.checked) {
        trimToggle.checked = true;
        document.getElementById('trimInputsRow').style.display = 'flex';
    }

    updateDurationSummary();
}

// Nudge time button handler (Integer Hundredths Math)
function nudgeTime(target, delta) {
    const input = document.getElementById(target === 'start' ? 'startTimeInput' : 'endTimeInput');
    if (!input) return;

    let sec = parseTimeToSeconds(input.value);
    const currentHundredths = Math.round(sec * 100);
    const deltaHundredths = Math.round(delta * 100);
    const newHundredths = Math.max(0, currentHundredths + deltaHundredths);
    sec = newHundredths / 100;

    input.value = formatSecondsToHHMMSSMS(sec);

    const html5 = document.getElementById('html5VideoPlayer');
    if (html5 && html5.style.display !== 'none') {
        html5.currentTime = sec;
    } else if (ytPlayer && ytPlayer.seekTo) {
        try { ytPlayer.seekTo(sec, true); } catch (e) {}
    }

    updateDurationSummary();
}

// Update calculated duration label
function updateDurationSummary() {
    const startInput = document.getElementById('startTimeInput');
    const endInput = document.getElementById('endTimeInput');
    if (!startInput || !endInput) return;

    const startSec = parseTimeToSeconds(startInput.value);
    const endSec = parseTimeToSeconds(endInput.value);
    const diff = Math.max(0, endSec - startSec);
    
    const cutLabel = document.getElementById('cutDurationLabel');
    if (cutLabel) {
        cutLabel.textContent = `${t('cut_duration')}${formatSecondsToHHMMSSMS(diff)} (${diff.toFixed(2)}s)`;
    }
}

// Preview / Test Selected Range in a continuous Loop
function playSelectedRange() {
    const startSec = parseTimeToSeconds(document.getElementById('startTimeInput').value);
    const endSec = parseTimeToSeconds(document.getElementById('endTimeInput').value);

    if (endSec <= startSec) {
        showError('שגיאה בטווח: זמן הסיום חייב להיות מאוחר יותר מזמן ההתחלה.');
        return;
    }
    hideError();

    const previewBtn = document.getElementById('previewRangeBtn');
    const stopBtn = document.getElementById('stopRangeBtn');
    previewBtn.style.display = 'none';
    stopBtn.style.display = 'inline-flex';

    if (rangePreviewInterval) clearInterval(rangePreviewInterval);

    // Initial seek and play
    if (ytPlayer && ytPlayer.seekTo) {
        try {
            ytPlayer.seekTo(startSec, true);
            ytPlayer.playVideo();
        } catch (e) {}
    } else {
        const html5 = document.getElementById('html5VideoPlayer');
        if (html5) {
            html5.currentTime = startSec;
            html5.play();
        }
    }

    // Monitor playback and loop continuously back to startSec
    rangePreviewInterval = setInterval(() => {
        let curTime = 0;
        if (ytPlayer && ytPlayer.getCurrentTime) {
            try { curTime = ytPlayer.getCurrentTime(); } catch (e) {}
        } else {
            const html5 = document.getElementById('html5VideoPlayer');
            if (html5) curTime = html5.currentTime || 0;
        }

        // Reached or passed end of selected range: loop back to start!
        if (curTime >= endSec || (curTime < startSec - 0.5 && curTime > 0.1)) {
            if (ytPlayer && ytPlayer.seekTo) {
                try {
                    ytPlayer.seekTo(startSec, true);
                    ytPlayer.playVideo();
                } catch (e) {}
            } else {
                const html5 = document.getElementById('html5VideoPlayer');
                if (html5) {
                    html5.currentTime = startSec;
                    html5.play();
                }
            }
        }
    }, 25);
}

function stopRangePreview() {
    if (rangePreviewInterval) {
        clearInterval(rangePreviewInterval);
        rangePreviewInterval = null;
    }

    if (ytPlayer && ytPlayer.pauseVideo) {
        try { ytPlayer.pauseVideo(); } catch (e) {}
    } else {
        const html5 = document.getElementById('html5VideoPlayer');
        if (html5) html5.pause();
    }

    document.getElementById('previewRangeBtn').style.display = 'inline-flex';
    document.getElementById('stopRangeBtn').style.display = 'none';
}

// Cancel in-progress download
async function cancelDownload() {
    if (!currentJobId) return;

    const cancelBtn = document.getElementById('cancelDownloadBtn');
    cancelBtn.disabled = true;
    cancelBtn.innerHTML = `<i class="fa-solid fa-spinner fa-spin"></i> ${t('cancel_download_btn')}...`;

    try {
        await fetch('/api/cancel-download', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ job_id: currentJobId })
        });
    } catch (e) {
        console.error("Cancel error:", e);
    }
}

// Helper: Create selectable pill card
function createPill(title, sub, val, isSelected, groupType) {
    const card = document.createElement('div');
    card.className = 'pill-card' + (isSelected ? ' selected' : '');
    card.innerHTML = `<strong>${title}</strong><span>${sub}</span>`;
    card.addEventListener('click', () => {
        const container = groupType === 'video' ? 
            document.getElementById('videoResolutionsList') : 
            document.getElementById('audioFormatsList');
        container.querySelectorAll('.pill-card').forEach(p => p.classList.remove('selected'));
        card.classList.add('selected');
        
        if (groupType === 'video') {
            selectedVideoQuality = val;
        } else {
            selectedAudioQuality = val;
        }
    });
    return card;
}

// Update tab visibility
function updateTabVisibility() {
    const videoOpt = document.getElementById('videoOptions');
    const audioOpt = document.getElementById('audioOptions');
    const imageOpt = document.getElementById('imageOptions');
    const trimmingSec = document.getElementById('trimmingSection');
    const syncBar = document.getElementById('playerControlSync');
    const playerWrapper = document.getElementById('playerWrapper');
    const imageWrapper = document.getElementById('imagePreviewWrapper');

    if (activeTab === 'video') {
        videoOpt.style.display = 'block';
        audioOpt.style.display = 'none';
        imageOpt.style.display = 'none';
        trimmingSec.style.display = 'block';
        if (currentMediaInfo && currentMediaInfo.is_youtube) {
            playerWrapper.style.display = 'block';
            imageWrapper.style.display = 'none';
            syncBar.style.display = 'flex';
        }
    } else if (activeTab === 'audio') {
        videoOpt.style.display = 'none';
        audioOpt.style.display = 'block';
        imageOpt.style.display = 'none';
        trimmingSec.style.display = 'block';
        if (currentMediaInfo && currentMediaInfo.is_youtube) {
            playerWrapper.style.display = 'block';
            imageWrapper.style.display = 'none';
            syncBar.style.display = 'flex';
        }
    } else if (activeTab === 'image') {
        videoOpt.style.display = 'none';
        audioOpt.style.display = 'none';
        imageOpt.style.display = 'block';
        trimmingSec.style.display = 'none';
        
        playerWrapper.style.display = 'none';
        imageWrapper.style.display = 'flex';
        syncBar.style.display = 'none';
        if (currentMediaInfo && currentMediaInfo.thumbnail) {
            document.getElementById('imagePreviewElement').src = currentMediaInfo.thumbnail;
        }
    }
}

// Start Download
async function startDownload() {
    if (!currentMediaInfo) return;

    const url = document.getElementById('urlInput').value.trim();
    const trimEnabled = document.getElementById('trimToggle').checked;
    const startTime = document.getElementById('startTimeInput').value;
    const endTime = document.getElementById('endTimeInput').value;
    
    let quality = 'best';
    if (activeTab === 'video') quality = selectedVideoQuality;
    if (activeTab === 'audio') quality = selectedAudioQuality;

    const customFilenameInput = document.getElementById('customFileNameInput');
    const customFilename = customFilenameInput ? customFilenameInput.value.trim() : '';

    const payload = {
        url: url,
        title: currentMediaInfo ? (currentMediaInfo.title || '') : '',
        media_type: activeTab,
        quality: quality,
        trim_enabled: activeTab === 'image' ? false : trimEnabled,
        start_time: startTime,
        end_time: endTime,
        custom_dir: customTargetDir || '',
        custom_filename: customFilename
    };

    const progressModal = document.getElementById('progressModal');
    const progressBarFill = document.getElementById('progressBarFill');
    const progressPercent = document.getElementById('progressPercent');
    const progressStatusText = document.getElementById('progressStatusText');
    const progressStatusIcon = document.getElementById('progressStatusIcon');
    const progressSpeed = document.getElementById('progressSpeed');
    const progressEta = document.getElementById('progressEta');
    const doneActions = document.getElementById('progressDoneActions');
    const cancelRow = document.getElementById('progressCancelRow');
    const cancelBtn = document.getElementById('cancelDownloadBtn');

    progressStatusIcon.className = 'fa-solid fa-circle-notch fa-spin status-icon';
    progressStatusIcon.style.color = '';
    progressModal.style.display = 'block';
    doneActions.style.display = 'none';
    cancelRow.style.display = 'flex';
    cancelBtn.disabled = false;
    cancelBtn.innerHTML = `<i class="fa-solid fa-ban"></i> ${t('cancel_download_btn')}`;

    progressBarFill.style.width = '0%';
    progressPercent.textContent = '0%';
    progressStatusText.textContent = t('downloading_status');
    progressSpeed.innerHTML = `<i class="fa-solid fa-gauge-high"></i> ${t('speed_label')}--`;
    progressEta.innerHTML = `<i class="fa-regular fa-hourglass-half"></i> ${t('eta_label')}--`;

    progressModal.scrollIntoView({ behavior: 'smooth' });

    try {
        const response = await fetch('/api/download', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify(payload)
        });

        const data = await response.json();
        if (!data.success) {
            progressStatusText.textContent = 'שגיאה: ' + (data.error || 'נכשל');
            progressStatusIcon.className = 'fa-solid fa-circle-xmark status-icon';
            progressStatusIcon.style.color = '#ef4444';
            return;
        }

        currentJobId = data.job_id;
        pollJobProgress(currentJobId);
    } catch (err) {
        progressStatusText.textContent = 'שגיאת תקשורת: ' + err.message;
        progressStatusIcon.className = 'fa-solid fa-circle-xmark status-icon';
        progressStatusIcon.style.color = '#ef4444';
    }
}

// Poll Progress
function pollJobProgress(jobId) {
    if (progressPollInterval) clearInterval(progressPollInterval);

    progressPollInterval = setInterval(async () => {
        try {
            const res = await fetch(`/api/progress/${jobId}`);
            const data = await res.json();
            if (!data.success || !data.job) return;

            const job = data.job;
            const progressBarFill = document.getElementById('progressBarFill');
            const progressPercent = document.getElementById('progressPercent');
            const progressStatusText = document.getElementById('progressStatusText');
            const progressStatusIcon = document.getElementById('progressStatusIcon');
            const progressSpeed = document.getElementById('progressSpeed');
            const progressEta = document.getElementById('progressEta');
            const doneActions = document.getElementById('progressDoneActions');

            const pct = Math.round(job.progress || 0);
            progressBarFill.style.width = pct + '%';
            progressPercent.textContent = pct + '%';
            progressStatusText.textContent = job.message || 'מעבד...';

            if (job.speed) {
                progressSpeed.innerHTML = `<i class="fa-solid fa-gauge-high"></i> ${escapeHtml(job.speed)}`;
            }
            if (job.eta) {
                progressEta.innerHTML = `<i class="fa-regular fa-hourglass-half"></i> ${t('eta_label')}${escapeHtml(job.eta)}`;
            }

            if (job.status === 'completed') {
                clearInterval(progressPollInterval);
                lastDownloadedFilename = job.filename || null;
                lastDownloadedFolder = job.dest_folder || null;
                progressBarFill.style.width = '100%';
                progressPercent.textContent = '100%';
                progressStatusText.textContent = t('file_saved_success');
                
                progressStatusIcon.className = 'fa-solid fa-circle-check status-icon';
                progressStatusIcon.style.color = '#10b981';

                document.getElementById('completedFileName').textContent = 
                    job.filename ? `${t('file_saved_success')}: ${job.filename}` : t('file_saved_success');
                doneActions.style.display = 'block';
                document.getElementById('progressCancelRow').style.display = 'none';
                loadHistory();
            } else if (job.status === 'cancelled') {
                clearInterval(progressPollInterval);
                progressBarFill.style.width = '0%';
                progressPercent.textContent = '✕';
                progressStatusText.textContent = t('download_cancelled');
                progressStatusIcon.className = 'fa-solid fa-ban status-icon';
                progressStatusIcon.style.color = '#94a3b8';
                document.getElementById('progressCancelRow').style.display = 'none';
            } else if (job.status === 'error') {
                clearInterval(progressPollInterval);
                progressStatusText.textContent = 'שגיאה: ' + (job.error || 'ארעה תקלה בעת ההורדה');
                progressPercent.textContent = '⚠️';
                progressStatusIcon.className = 'fa-solid fa-circle-xmark status-icon';
                progressStatusIcon.style.color = '#ef4444';
                document.getElementById('progressCancelRow').style.display = 'none';
            }
        } catch (e) {
            console.error("Progress poll error:", e);
        }
    }, 450);
}

// Open folder (and highlight file if provided)
async function openFolder(filename = null, folder = null) {
    try {
        await fetch('/api/open-folder', { 
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ filename: filename, folder: folder })
        });
    } catch (e) {
        console.error('Error opening folder:', e);
    }
}

// Load Recent Downloads History
async function loadHistory() {
    const historyList = document.getElementById('historyList');
    try {
        const res = await fetch('/api/downloads/history');
        const data = await res.json();
        if (data.success && data.files && data.files.length > 0) {
            historyList.innerHTML = '';
            data.files.forEach(file => {
                const item = document.createElement('div');
                item.className = 'history-item';
                item.title = t('history_click_hint');
                
                let icon = 'fa-file';
                const lower = file.name.toLowerCase();
                if (lower.endsWith('.mp4') || lower.endsWith('.mkv') || lower.endsWith('.webm')) icon = 'fa-file-video';
                else if (lower.endsWith('.mp3') || lower.endsWith('.wav') || lower.endsWith('.flac') || lower.endsWith('.m4a')) icon = 'fa-file-audio';
                else if (lower.endsWith('.jpg') || lower.endsWith('.jpeg') || lower.endsWith('.png') || lower.endsWith('.webp')) icon = 'fa-file-image';

                item.innerHTML = `
                    <div class="history-item-left">
                        <i class="fa-solid ${icon} history-file-icon"></i>
                        <span class="history-name" title="${escapeHtml(file.name)}">${escapeHtml(file.name)}</span>
                    </div>
                    <div class="history-meta">
                        <span>${escapeHtml(file.size)}</span>
                        <span>${escapeHtml(file.modified)}</span>
                    </div>
                `;
                
                item.addEventListener('click', () => openFolder(file.name, file.folder));
                historyList.appendChild(item);
            });
        } else {
            historyList.innerHTML = `<div class="empty-history">${t('empty_history')}</div>`;
        }
    } catch (e) {
        historyList.innerHTML = `<div class="empty-history">${t('history_error')}</div>`;
    }
}

// Helper functions for UI states
function showLoading(show) {
    document.getElementById('loadingIndicator').style.display = show ? 'flex' : 'none';
}

function showError(msg) {
    document.getElementById('errorMessage').textContent = msg;
    document.getElementById('errorBanner').style.display = 'flex';
}

function hideError() {
    document.getElementById('errorBanner').style.display = 'none';
}

// Global Toast Notification
function showToast(message) {
    const toast = document.getElementById('toastNotification');
    const toastMsg = document.getElementById('toastMessage');
    if (!toast || !toastMsg) return;
    toastMsg.textContent = message;
    toast.style.display = 'flex';
    clearTimeout(window._toastTimer);
    window._toastTimer = setTimeout(() => {
        toast.style.display = 'none';
    }, 3200);
}

// Global hotkey trigger callback (invoked by Python pywebview)
window.handleGlobalPasteUrl = function(url) {
    if (!url || typeof url !== 'string') return;
    const cleanUrl = url.trim();
    if (!cleanUrl) return;

    const urlInput = document.getElementById('urlInput');
    const clearBtn = document.getElementById('clearBtn');
    const inspectBtn = document.getElementById('inspectBtn');

    if (urlInput) {
        urlInput.value = cleanUrl;
        if (clearBtn) clearBtn.style.display = 'inline-flex';
        showToast(t('toast_hotkey_pasted'));
        if (inspectBtn) {
            inspectBtn.click();
        }
    }
};


let depPollInterval = null;

async function checkDependencyInstallationStatus() {
    try {
        const res = await fetch('/api/dependencies/status');
        const data = await res.json();
        const progressBox = document.getElementById('engineInstallProgress');
        const installBtn = document.getElementById('installEnginesBtn');
        const msgEl = document.getElementById('engineInstallMsg');
        const pctEl = document.getElementById('engineInstallPercent');
        const barEl = document.getElementById('engineInstallProgressBar');
        const installContainer = document.getElementById('engineInstallContainer');

        if (data.is_downloading) {
            if (installContainer) installContainer.style.display = 'block';
            if (progressBox) progressBox.style.display = 'block';
            if (installBtn) installBtn.style.display = 'none';
            if (msgEl) msgEl.textContent = data.step || t('installing_engines');
            if (pctEl) pctEl.textContent = (data.percent || 0) + '%';
            if (barEl) barEl.style.width = (data.percent || 0) + '%';

            if (!depPollInterval) {
                depPollInterval = setInterval(checkDependencyInstallationStatus, 1500);
            }
        } else {
            if (depPollInterval) {
                clearInterval(depPollInterval);
                depPollInterval = null;
            }
            if (data.engines && data.engines.yt_dlp.found && data.engines.ffmpeg.found) {
                if (installContainer) installContainer.style.display = 'none';
                if (progressBox) progressBox.style.display = 'none';
                const ytBadge = document.getElementById('ytStatusBadge');
                const ffmpegBadge = document.getElementById('ffmpegStatusBadge');
                if (ytBadge) {
                    ytBadge.textContent = t('engine_isolated');
                    ytBadge.className = 'badge badge-cyan';
                }
                if (ffmpegBadge) {
                    ffmpegBadge.textContent = t('engine_isolated');
                    ffmpegBadge.className = 'badge badge-cyan';
                }
            } else {
                if (progressBox) progressBox.style.display = 'none';
                if (installBtn) {
                    installBtn.style.display = 'block';
                    installBtn.disabled = false;
                }
                if (data.error) {
                    showToast(data.error, 'error');
                }
            }
        }
    } catch (err) {
        console.error('Error checking dep status:', err);
    }
}

async function startDependencyInstallation() {
    const installBtn = document.getElementById('installEnginesBtn');
    const progressBox = document.getElementById('engineInstallProgress');
    const msgEl = document.getElementById('engineInstallMsg');
    const pctEl = document.getElementById('engineInstallPercent');
    const barEl = document.getElementById('engineInstallProgressBar');

    if (installBtn) installBtn.style.display = 'none';
    if (progressBox) progressBox.style.display = 'block';
    if (msgEl) msgEl.textContent = t('installing_engines');
    if (pctEl) pctEl.textContent = '0%';
    if (barEl) barEl.style.width = '0%';

    try {
        await fetch('/api/dependencies/install', { method: 'POST' });
        if (!depPollInterval) {
            depPollInterval = setInterval(checkDependencyInstallationStatus, 1500);
        }
    } catch (err) {
        console.error('Error starting dep install:', err);
        if (installBtn) installBtn.style.display = 'block';
        if (progressBox) progressBox.style.display = 'none';
    }
}


// Rust version: the window is a plain browser window, so the hotkey and the tray leave their
// message on the server and the open page picks it up (only while it is on screen).
setInterval(async () => {
    if (document.visibilityState !== 'visible') return;
    try {
        const data = await (await fetch('/api/pending-url')).json();
        if (data && data.url) window.handleGlobalPasteUrl(data.url);
    } catch (e) { /* the server is restarting */ }
}, 1000);
window.addEventListener('focus', () => { if (window.checkForUpdate) window.checkForUpdate(); });
