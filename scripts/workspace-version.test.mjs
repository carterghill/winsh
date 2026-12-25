import assert from 'node:assert/strict';
import test from 'node:test';
import { workspaceVersion } from './workspace-version.mjs';

test('bump only the workspace version with license first and Windows line endings', () => {
    const before = '[workspace.package]\r\nlicense = "MIT"\r\n# Release\r\nversion = "';
    const after = '" # keep\r\n[workspace.dependencies.example]\r\nversion = "0.2.0"\r\n';
    const { current, withVersion } = workspaceVersion(before + '0.2.0' + after);
    assert.equal(current, '0.2.0');
    assert.equal(withVersion('0.3.0'), before + '0.3.0' + after);
});

test('missing workspace version does not select another table', () => {
    const manifest = '[workspace.package]\nlicense = "MIT"\n[dependencies.example]\nversion = "1.2.3"';
    assert.throws(() => workspaceVersion(manifest), /Cannot find the Cargo workspace version/);
});
