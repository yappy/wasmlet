const namedKeyCodes = new Map([
    ["ArrowLeft", 37],
    ["ArrowUp", 38],
    ["ArrowRight", 39],
    ["ArrowDown", 40],
    [" ", 32],
]);

function awtKeyCode(event) {
    const namedCode = namedKeyCodes.get(event.key);
    if (namedCode !== undefined) {
        return namedCode;
    }
    // Java distinguishes numpad digits from the digits above the letter keys.
    if (/^Numpad[0-9]$/.test(event.code) && /^[0-9]$/.test(event.key)) {
        return 96 + Number(event.code.at(-1));
    }
    if (/^[a-z0-9]$/i.test(event.key)) {
        return event.key.toUpperCase().charCodeAt(0);
    }
}

export function bindAppletInput(display, sendKey, sendMouse, signal) {
    const heldKeys = new Map();
    let mousePress;

    display.addEventListener("keydown", (event) => {
        if (event.isComposing || event.ctrlKey || event.altKey || event.metaKey) {
            return;
        }
        const keyCode = awtKeyCode(event);
        if (keyCode === undefined) {
            return;
        }
        event.preventDefault();
        const id = event.code || event.key;
        if (heldKeys.has(id)) {
            return;
        }
        const keyChar = event.key.length === 1 ? event.key.charCodeAt(0) : 0xffff;
        heldKeys.set(id, [keyCode, keyChar]);
        sendKey(true, keyCode, keyChar);
    }, { signal });

    display.addEventListener("keyup", (event) => {
        const id = event.code || event.key;
        const key = heldKeys.get(id);
        if (key !== undefined) {
            event.preventDefault();
            heldKeys.delete(id);
            sendKey(false, ...key);
        }
    }, { signal });

    function coordinates(event) {
        const bounds = display.getBoundingClientRect();
        return [
            Math.floor((event.clientX - bounds.left) * display.width / bounds.width),
            Math.floor((event.clientY - bounds.top) * display.height / bounds.height),
        ];
    }

    display.addEventListener("mousedown", (event) => {
        if (event.button === 0) {
            display.focus({ preventScroll: true });
            mousePress = coordinates(event);
            sendMouse(true, ...mousePress);
        }
    }, { signal });

    window.addEventListener("mouseup", (event) => {
        if (event.button === 0 && mousePress !== undefined) {
            mousePress = undefined;
            sendMouse(false, ...coordinates(event));
        }
    }, { signal, capture: true });

    function releaseInput() {
        for (const key of heldKeys.values()) {
            if (signal.aborted) {
                return;
            }
            sendKey(false, ...key);
        }
        heldKeys.clear();
        if (mousePress !== undefined && !signal.aborted) {
            const point = mousePress;
            mousePress = undefined;
            sendMouse(false, ...point);
        }
    }

    display.addEventListener("blur", releaseInput, { signal });
    window.addEventListener("blur", releaseInput, { signal });
}
