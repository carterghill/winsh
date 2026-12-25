export function workspaceVersion(manifest) {
    // Stop at the next table so a dependency version can never be bumped instead.
    const section = manifest.split(/^(?=[ \t]*\[)/m)
        .find(table => table.trimStart().startsWith('[workspace.package]'));
    const version = section?.match(/^[ \t]*version[ \t]*=[ \t]*["'](\d+\.\d+\.\d+)["']/dm);
    if (!version) throw new Error('Cannot find the Cargo workspace version.');
    const start = manifest.indexOf(section) + version.indices[1][0];
    return {
        current: version[1],
        withVersion: next => manifest.slice(0, start) + next + manifest.slice(start + version[1].length),
    };
}
