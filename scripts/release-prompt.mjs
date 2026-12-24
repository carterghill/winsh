import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

function validateVersion(next, current) {
    const parts = next.split('.').map(Number);
    if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(next)) {
        throw new Error('Enter a version in X.Y.Z format.');
    }
    if (parts.some(part => part > 65535)) {
        throw new Error('Windows file versions require each number to be between 0 and 65535.');
    }
    const previous = current.split('.').map(Number);
    const index = parts.findIndex((part, i) => part !== previous[i]);
    if (index === -1 || parts[index] < previous[index]) {
        console.warn(`Warning: ${next} is equal to or lower than the current version (${current}).`);
    }
}

async function promptVersion(current) {
    const input = createInterface({
        input: process.stdin,
        output: process.stdout,
        terminal: process.platform === 'win32' ? false : undefined,
    });
    try {
        input.setPrompt(`Release version (X.Y.Z, current ${current}): `);
        input.prompt();
        for await (const line of input) return line.trim();
        throw new Error('Release cancelled.');
    } finally {
        input.close();
    }
}

function editNotes() {
    const dir = mkdtempSync(join(tmpdir(), 'winsh-release-'));
    const file = join(dir, 'release.md');
    try {
        writeFileSync(file, '');
        console.log('Paste your Markdown in Vim. Press Esc, then :wq to release or :cq to cancel.');
        const { error, status } = spawnSync('vim', [
            '-n', '-i', 'NONE', '--cmd', 'set encoding=utf-8',
            '-c', 'set paste showmode', '-c', 'startinsert', file,
        ], { stdio: 'inherit' });
        if (error?.code === 'ENOENT') throw new Error('Install Vim and make sure vim is on PATH.');
        if (error) throw error;
        if (status !== 0) throw new Error('Release cancelled. Vim exited without confirming the description.');

        const notes = readFileSync(file, 'utf8').replace(/\r\n/g, '\n').trimEnd();
        if (!notes) throw new Error('Release cancelled. A release description is required.');
        return notes;
    } finally {
        rmSync(dir, { recursive: true, force: true });
    }
}

export async function prompt(current) {
    const version = await promptVersion(current);
    validateVersion(version, current);
    return { version, notes: editNotes() };
}
