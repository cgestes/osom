// An absolute v1 account omitted its protocol. Only the browser's existing
// device settings can claim it. Web Locks serialize the claim across tabs.
export async function adoptBrowserPairing(configKey, snapshot, legacyKey, ownerKey, account, adoptedKey) {
    if (!navigator.locks || !localStorage.getItem(legacyKey)) return;
    await navigator.locks.request("osom.gateway-storage-v2", () => {
        if (localStorage.getItem(configKey) !== snapshot) return;
        const claimed = localStorage.getItem(ownerKey);
        if (claimed !== null && claimed !== account) return;
        const token = localStorage.getItem(legacyKey);
        if (!token) return;
        localStorage.setItem(ownerKey, account);
        // Fresh pairings use a separate, higher-priority key. A concurrent
        // pairing can never be overwritten by the imported credential.
        if (localStorage.getItem(adoptedKey) === null) localStorage.setItem(adoptedKey, token);
    });
}
