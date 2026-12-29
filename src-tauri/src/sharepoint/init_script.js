(function () {
	const HOST_ALLOW = ['sharepoint.com', 'svc.ms', 'microsoftstream.com'];

	if (!HOST_ALLOW.some((d) => location.hostname.includes(d))) {
		return;
	}

	if (window.__svHookInstalled) {
		return;
	}
	window.__svHookInstalled = true;

	function send(payload) {
		try {
			if (typeof window.__svNotify === 'function') {
				window.__svNotify(JSON.stringify(payload));
			}
		} catch {}
	}

	const KNOWN_DONORS = [
		'RenderListDataAsStream?@a1=',
		'RenderListDataAsStream?@listUrl',
		'SP.List.GetListDataAsStream?listFullUrl',
	];

	function matchesDonor(url) {
		return typeof url === 'string' && KNOWN_DONORS.some((k) => url.includes(k));
	}

	function emitTranscriptMetadata(json) {
		try {
			let tr = null;
			if (json?.media?.transcripts?.length) {
				tr = json.media.transcripts.find((t) => t.isDefault) || json.media.transcripts[0];
			} else if (
				Array.isArray(json?.value) &&
				json.value.length &&
				json.value[0]?.temporaryDownloadUrl
			) {
				tr = json.value.find((t) => t.isDefault) || json.value[0];
			} else if (json?.temporaryDownloadUrl) {
				tr = json;
			}
			if (tr?.temporaryDownloadUrl) {
				send({
					kind: 'transcript_meta',
					pageUrl: window.location.href,
					transcriptUrl: tr.temporaryDownloadUrl,
					transcriptDisplayName: tr.displayName || null,
					transcriptLanguageTag: tr.languageTag || null,
				});
			}
		} catch {}
	}

	function isSpApiUrl(url) {
		return typeof url === 'string' && /\/_api\/v[0-9.]+\//.test(url) && url.includes('sharepoint');
	}

	function isTranscriptMetaUrl(url) {
		return (
			typeof url === 'string' &&
			url.includes('transcripts') &&
			!url.includes('/content') &&
			!url.includes('/cdnmedia/')
		);
	}

	function emitSpBearerIfValid(authHeader) {
		if (typeof authHeader === 'string' && /^Bearer\s+/i.test(authHeader.trim())) {
			send({
				kind: 'sp_api_bearer',
				pageUrl: window.location.href,
				spApiBearer: authHeader.trim(),
			});
		}
	}

	// Intercept fetch() as backup alongside CDP Network domain
	const origFetch = window.fetch;
	if (typeof origFetch === 'function') {
		window.fetch = async function (input, init) {
			const url = typeof input === 'string' ? input : input?.url || '';
			let authHeader = '';
			try {
				const hdrs = (input && typeof input === 'object' && input.headers) || init?.headers;
				if (hdrs && typeof hdrs.get === 'function') {
					authHeader = hdrs.get('authorization') || '';
				} else if (Array.isArray(hdrs)) {
					const hit = hdrs.find(
						(p) => Array.isArray(p) && String(p[0]).toLowerCase() === 'authorization',
					);
					authHeader = hit ? String(hit[1] || '') : '';
				} else if (hdrs && typeof hdrs === 'object') {
					for (const k of Object.keys(hdrs)) {
						if (k.toLowerCase() === 'authorization') {
							authHeader = String(hdrs[k] || '');
							break;
						}
					}
				}
			} catch {}
			if (isSpApiUrl(url)) {
				emitSpBearerIfValid(authHeader);
			}
			const res = await origFetch.apply(this, arguments);
			try {
				if (matchesDonor(url)) {
					const clone = res.clone();
					clone
						.json()
						.then((json) => {
							send({
								kind: 'donor_json',
								pageUrl: window.location.href,
								donorJson: json,
							});
						})
						.catch(() => {});
				} else if (isTranscriptMetaUrl(url)) {
					const clone = res.clone();
					clone
						.json()
						.then(emitTranscriptMetadata)
						.catch(() => {});
				}
			} catch {}
			return res;
		};
	}

	// Intercept XMLHttpRequest as backup alongside CDP Network domain
	const origOpen = XMLHttpRequest.prototype.open;
	const origSetRequestHeader = XMLHttpRequest.prototype.setRequestHeader;
	const origSend = XMLHttpRequest.prototype.send;
	XMLHttpRequest.prototype.open = function (method, url) {
		this.__svUrl = typeof url === 'string' ? url : '';
		return origOpen.apply(this, arguments);
	};
	XMLHttpRequest.prototype.setRequestHeader = function (name, value) {
		if (
			typeof name === 'string' &&
			name.toLowerCase() === 'authorization' &&
			isSpApiUrl(this.__svUrl)
		) {
			emitSpBearerIfValid(String(value || ''));
		}
		return origSetRequestHeader.apply(this, arguments);
	};
	XMLHttpRequest.prototype.send = function () {
		if (matchesDonor(this.__svUrl)) {
			this.addEventListener('load', function () {
				try {
					const json = JSON.parse(this.responseText);
					send({
						kind: 'donor_json',
						pageUrl: window.location.href,
						donorJson: json,
					});
				} catch {}
			});
		} else if (isTranscriptMetaUrl(this.__svUrl)) {
			this.addEventListener('load', function () {
				try {
					emitTranscriptMetadata(JSON.parse(this.responseText));
				} catch {}
			});
		}
		return origSend.apply(this, arguments);
	};

	let sentGFileInfo = false;
	let sentPlayerReady = false;
	let sentAccessDenied = false;
	let sentThrottled = false;
	let sentAttentionNeeded = false;
	let accessDeniedFirstSeenAt = 0;

	function readThrottled() {
		const spCtxThrottled =
			typeof window._spPageContextInfo?.serverRequestPath === 'string' &&
			window._spPageContextInfo.serverRequestPath.toLowerCase().includes('throttle.htm');
		const urlThrottled = location.pathname.toLowerCase().includes('throttle.htm');
		const domThrottled = Boolean(document.querySelector('script[src*="throttleerror.js"]'));
		if (!spCtxThrottled && !urlThrottled && !domThrottled) {
			return null;
		}
		const errorText = document.querySelector('#errortext')?.textContent?.trim() || '';
		const message = errorText || 'SharePoint throttled request (throttle.htm).';
		return { message };
	}

	function readAccessDenied() {
		const reqCtxDenied =
			window.g_requestAccessContext &&
			window.g_requestAccessContext.isCurrentUserHasAccessToSource === false;
		const spCtxDenied =
			typeof window._spPageContextInfo?.serverRequestPath === 'string' &&
			window._spPageContextInfo.serverRequestPath.toLowerCase().includes('accessdenied.aspx');
		const urlDenied = location.pathname.toLowerCase().includes('accessdenied.aspx');

		const headerEl = document.querySelector('.ModernAccContentHeader');
		const subHeaderEl = document.querySelector('.ModernAccContentSubHeader');
		const customMsgEl = document.querySelector('.ModernAccCustomSiteMessageBody');
		const classicMsgEl = document.querySelector(
			'#ctl00_PlaceHolderMain_lblAccessDenied, #AccessDeniedMessage',
		);

		const header = headerEl?.textContent?.trim() || '';
		const subHeader = subHeaderEl?.textContent?.trim() || '';
		const customMsg = customMsgEl?.textContent?.trim() || '';
		const classicMsg = classicMsgEl?.textContent?.trim() || '';

		const modernDomDenied =
			Boolean(headerEl || subHeaderEl) ||
			/you need access|you don't have access/i.test(`${header} ${subHeader}`) ||
			(document.title === 'You need access' &&
				Boolean(document.querySelector('.ModernAccSendBtn, #ModernAccessDeniedRoot')));

		if (!modernDomDenied && !reqCtxDenied && !spCtxDenied && !urlDenied && !classicMsg) {
			return null;
		}

		const message = customMsg || subHeader || header || classicMsg;
		if (message) {
			return { message };
		}

		// Give React ~600ms to render the human-readable access denied text before falling back.
		const now = Date.now();
		if (!accessDeniedFirstSeenAt) {
			accessDeniedFirstSeenAt = now;
			return null;
		}
		if (now - accessDeniedFirstSeenAt < 600) {
			return null;
		}
		return { message: "You don't have access to this item." };
	}

	function readGFileInfo() {
		const g = window.g_fileInfo;
		if (!g || typeof g !== 'object') return null;
		const transformUrl = g['.providerCdnTransformUrl'] || g['.transformUrl'] || '';
		const downloadUrl = g.downloadUrl || g['.downloadUrl'] || '';
		const spItemUrl = g['.spItemUrl'] || '';
		if (!transformUrl && !downloadUrl && !spItemUrl) return null;
		const pathLeaf =
			typeof g.path === 'string' ? g.path.split('/').filter(Boolean).pop() || '' : '';
		const isPlaceholder = (s) => {
			if (typeof s !== 'string') return true;
			const t = s.trim();
			return !t || /^<[^>]+>$/.test(t);
		};
		const name = [g.FileLeafRef, g.name, pathLeaf, g.Title].find((c) => !isPlaceholder(c)) || '';
		const uniqueId = g.UniqueId || g.uniqueId || '';
		const extension = g.extension || '';
		const driveAccessToken = g['.driveAccessTokenV21'] || g['.driveAccessToken'] || '';
		const hasTranscripts = typeof g.hasTranscripts === 'boolean' ? g.hasTranscripts : null;
		const isDownloadBlocked = typeof g.isDownloadBlocked === 'boolean' ? g.isDownloadBlocked : null;
		const expectedSize =
			typeof g.size === 'number' && Number.isFinite(g.size) && g.size > 0
				? Math.floor(g.size)
				: null;
		return {
			transformUrl: typeof transformUrl === 'string' ? transformUrl : String(transformUrl || ''),
			downloadUrl: typeof downloadUrl === 'string' ? downloadUrl : '',
			spItemUrl: typeof spItemUrl === 'string' ? spItemUrl : '',
			name: typeof name === 'string' ? name : '',
			fileRef: typeof uniqueId === 'string' ? uniqueId : '',
			extension: typeof extension === 'string' ? extension : '',
			driveAccessToken: typeof driveAccessToken === 'string' ? driveAccessToken : '',
			hasTranscripts,
			isDownloadBlocked,
			expectedSize,
		};
	}

	function detectAttentionNeeded() {
		if (sentGFileInfo || sentPlayerReady || sentAccessDenied || sentThrottled) {
			return null;
		}
		const challengeEl = document.querySelector(
			'#challenge-form, #challenge-stage, .cf-turnstile, .g-recaptcha, .h-captcha, #hipChallenge, #enforcementFrame, iframe[src*="challenges.cloudflare.com"], iframe[src*="turnstile"], iframe[src*="recaptcha"], iframe[src*="hcaptcha"], iframe[src*="arkoselabs"]',
		);
		if (challengeEl) {
			return { message: 'Verification or bot check required' };
		}
		const title = (document.title || '').trim();
		if (/just a moment|attention required|verify you are human|security check/i.test(title)) {
			return { message: 'Verification or bot check required' };
		}
		return null;
	}

	function scanPage() {
		if (!sentGFileInfo) {
			const info = readGFileInfo();
			if (info && typeof window.__svNotify === 'function') {
				sentGFileInfo = true;
				send({
					kind: 'g_file_info',
					pageUrl: window.location.href,
					transformUrl: info.transformUrl,
					downloadUrl: info.downloadUrl,
					spItemUrl: info.spItemUrl,
					name: info.name,
					fileRef: info.fileRef,
					extension: info.extension,
					isDownloadBlocked: info.isDownloadBlocked,
					driveAccessToken: info.driveAccessToken,
					hasTranscripts: info.hasTranscripts,
					expectedSize: info.expectedSize,
				});
			}
		}

		if (!sentThrottled && typeof window.__svNotify === 'function') {
			const throttled = readThrottled();
			if (throttled) {
				sentThrottled = true;
				send({
					kind: 'throttled',
					pageUrl: window.location.href,
					message: throttled.message,
				});
			}
		}

		if (!sentAccessDenied && typeof window.__svNotify === 'function') {
			const denied = readAccessDenied();
			if (denied) {
				sentAccessDenied = true;
				send({
					kind: 'access_denied',
					pageUrl: window.location.href,
					message: denied.message,
				});
			}
		}

		if (
			!sentPlayerReady &&
			typeof window.__svNotify === 'function' &&
			document.querySelector('.StreamWebApp-container, .OnePlayer-container')
		) {
			sentPlayerReady = true;
			send({
				kind: 'player_ready',
				pageUrl: window.location.href,
				playerReady: true,
			});
		}

		if (!sentAttentionNeeded && typeof window.__svNotify === 'function') {
			const attention = detectAttentionNeeded();
			if (attention) {
				sentAttentionNeeded = true;
				send({
					kind: 'attention_needed',
					pageUrl: window.location.href,
					message: attention.message,
				});
			}
		}
	}

	scanPage();

	const notifyLoad = () => {
		send({
			kind: 'page_loaded',
			pageUrl: window.location.href,
		});
		scanPage();
	};

	if (document.readyState === 'loading') {
		document.addEventListener('DOMContentLoaded', notifyLoad);
	} else {
		notifyLoad();
	}

	const timer = setInterval(() => {
		scanPage();
		if ((sentGFileInfo && sentPlayerReady) || sentAccessDenied || sentThrottled) {
			clearInterval(timer);
		}
	}, 150);
})();
