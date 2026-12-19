import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';

function git(...args) {
    return execFileSync('git', args, {
        encoding: 'utf8', stdio: ['inherit', 'pipe', 'inherit'],
    }).trim();
}

function higherVersion(next, current) {
    if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(next)) return false;
    const parts = next.split('.').map(Number);
    if (!parts.every(Number.isSafeInteger)) return false;
    const previous = current.split('.').map(Number);
    const index = parts.findIndex((part, i) => part !== previous[i]);
    return index !== -1 && parts[index] > previous[index];
}

async function prompt(current) {
    const input = createInterface({ input: process.stdin, output: process.stdout });
    const lines = input[Symbol.asyncIterator]();
    async function ask(question) {
        process.stdout.write(question);
        const { value, done } = await lines.next();
        if (done) throw new Error('Release cancelled.');
        return value.trim();
    }
    try {
        const version = await ask(`New version (higher than ${current}, X.Y.Z): `);
        if (!higherVersion(version, current)) {
            throw new Error(`Enter a version in X.Y.Z format higher than ${current}.`);
        }
        const notes = await ask('Release description: ');
        if (!notes) throw new Error('A release description is required.');
        return { version, notes };
    } finally {
        input.close();
    }
}

async function release() {
    const branch = git('branch', '--show-current');
    const isLegacyDefault = branch === 'master' &&
        git('branch', '-r', '--list', 'origin/HEAD', '--format=%(symref)') === 'refs/remotes/origin/master';
    if (branch !== 'main' && !isLegacyDefault) throw new Error('Run npm run release from main.');
    if (git('status', '--porcelain')) throw new Error('Commit or stash changes before releasing.');

    git('fetch', '--tags', 'origin');
    if (isLegacyDefault && git('branch', '-a', '--list', 'main', 'origin/main')) {
        throw new Error('Run npm run release from main.');
    }
    const ahead = git('branch', '-a', '--no-merged', 'HEAD', '--list',
        'release', 'origin/release', `origin/${branch}`);
    if (ahead) throw new Error(`Integrate these branches into ${branch} before releasing:\n${ahead}`);

    const manifest = readFileSync('Cargo.toml', 'utf8');
    const versionLine = /^(\[workspace\.package\]\s+version = ")(\d+\.\d+\.\d+)"/m;
    const current = manifest.match(versionLine)?.[2];
    if (!current) throw new Error('Cannot find the Cargo workspace version.');
    console.log(`This will commit the new version and push ${branch} and release to origin.`);
    const { version, notes } = await prompt(current);

    if (git('tag', '--list', `v${version}`)) throw new Error(`Tag v${version} already exists.`);
    if (git('branch', '--show-current') !== branch || git('status', '--porcelain')) {
        throw new Error('The branch or working tree changed while prompting. Run again.');
    }

    writeFileSync('Cargo.toml', manifest.replace(versionLine, (_, prefix) => `${prefix}${version}"`));
    execFileSync('cargo', ['update', '-p', 'winsh', '-p', 'winsh-terminal'], { stdio: 'inherit' });
    git('commit', '-m', `Release v${version}`, '-m', notes, '--', 'Cargo.toml', 'Cargo.lock');

    if (git('branch', '--list', 'release')) git('switch', 'release');
    else git('switch', '-c', 'release');
    try {
        git('merge', '--ff-only', branch);
        git('push', '--atomic', 'origin', `refs/heads/${branch}`, 'refs/heads/release');
    } finally {
        git('switch', branch);
    }
    console.log(`Pushed v${version}. Follow the Release workflow in GitHub Actions.`);
}

release().catch(error => {
    console.error(error.message);
    process.exitCode = 1;
});
