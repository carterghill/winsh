import { createInterface } from 'node:readline';

function validateVersion(next, current) {
    const parts = next.split('.').map(Number);
    if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(next) ||
        !parts.every(Number.isSafeInteger)) {
        throw new Error('Enter a version in X.Y.Z format.');
    }
    const previous = current.split('.').map(Number);
    const index = parts.findIndex((part, i) => part !== previous[i]);
    if (index === -1 || parts[index] < previous[index]) {
        console.warn(`Warning: ${next} is equal to or lower than the current version (${current}).`);
    }
}

export async function prompt(current) {
    // Let the Windows console edit and echo the line. Readline's raw-mode
    // editor can lose track of wrapped rows during a paste and redraw below them.
    const input = createInterface({
        input: process.stdin,
        output: process.stdout,
        terminal: process.platform === 'win32' ? false : undefined,
    });
    const lines = input[Symbol.asyncIterator]();
    async function ask(question) {
        input.setPrompt(question);
        input.prompt();
        const { value, done } = await lines.next();
        if (done) throw new Error('Release cancelled.');
        return value.trim();
    }
    try {
        const version = await ask(`Release version (X.Y.Z, current ${current}): `);
        validateVersion(version, current);
        const notes = await ask('Release description: ');
        if (!notes) throw new Error('A release description is required.');
        return { version, notes };
    } finally {
        input.close();
    }
}
