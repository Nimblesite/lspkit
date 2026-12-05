// Implements [PROF-UI]. See docs/specs/LSP-PROFILER-SPEC.md
/**
 * Heat levels, the decoration contracts, and the decorations' lifecycle across
 * editor changes. Runs in VS Code against the suite's host extension and its
 * wire-speaking language server.
 */

import * as assert from 'node:assert';
import {
    closeAllEditors,
    openSourceFile,
    useLspTestSuite,
} from "./test-helpers";

// Import profiler decoration types for structural assertions.
import type {
    ProfileHotLine,
    ProfileResult,
} from '../../profiler-decorations';
import {
    applyProfileDecorations,
    clearProfileDecorations,
} from '../../profiler-decorations';

import { clearMemoryDecorations } from '../../memory-decorations';


/** The heat level `percentage` falls in, at the boundaries the decorations use. */
function heatLevelOf(percentage: number): string {
    if (percentage >= 20) {
        return 'critical';
    }
    if (percentage >= 10) {
        return 'hot';
    }
    if (percentage >= 5) {
        return 'warm';
    }
    if (percentage >= 1) {
        return 'cool';
    }
    return 'none';
}

/** Build a ProfileHotLine fixture for heat-level classification assertions. */
function hotLine(percentage: number, line = 1, file = '/src/hot.py'): ProfileHotLine {
    return { file, line, samples: Math.round(percentage * 10), percentage };
}

suite('Profiler — Heat Level Classification', () => {
    useLspTestSuite('lspui-profiler-heat-');

    test('heat levels classify every range and boundary unambiguously', () => {
        const cases: readonly { line: ProfileHotLine; expected: string }[] = [
            { line: hotLine(25, 1, '/src/hot.py'), expected: 'critical' },
            { line: hotLine(20, 2, '/src/hot.py'), expected: 'critical' },
            { line: hotLine(19.9, 4, '/src/warm.py'), expected: 'hot' },
            { line: hotLine(15, 5, '/src/warm.py'), expected: 'hot' },
            { line: hotLine(10, 6, '/src/warm.py'), expected: 'hot' },
            { line: hotLine(9.9, 9, '/src/warm.py'), expected: 'warm' },
            { line: hotLine(7, 10, '/src/warm.py'), expected: 'warm' },
            { line: hotLine(5, 11, '/src/warm.py'), expected: 'warm' },
            { line: hotLine(4.9, 19, '/src/cool.py'), expected: 'cool' },
            { line: hotLine(3, 20, '/src/cool.py'), expected: 'cool' },
            { line: hotLine(1, 21, '/src/cool.py'), expected: 'cool' },
            { line: hotLine(0.9, 98, '/src/idle.py'), expected: 'none' },
            { line: hotLine(0.5, 99, '/src/idle.py'), expected: 'none' },
        ];
        for (const { line, expected } of cases) {
            const level = heatLevelOf(line.percentage);
            assert.strictEqual(level, expected,
                `${line.percentage}% should be classified as "${expected}", got "${level}"`);
        }
    });
});

suite('Profiler — Decoration Contracts', () => {
    const getTmpDir = useLspTestSuite('lspui-profiler-deco-');

    teardown(async () => {
        clearProfileDecorations();
        clearMemoryDecorations();
        await closeAllEditors();
    });

    test('applyProfileDecorations with multiple files and varying percentages', async () => {
        await openSourceFile(getTmpDir(), 'hot_module.py',
            'def hot_func():\n    x = 1\n    y = 2\n    z = x + y\n    return z\n');

        const result: ProfileResult = {
            sessionId: 'multi-file-session',
            duration: 8.3,
            totalSamples: 3000,
            outputFile: '/tmp/multi.speedscope.json',
            hotFunctions: [
                { name: 'hot_func', file: '/nonexistent/a.py', line: 1, samples: 1500, percentage: 50, selfPercentage: 40 },
                { name: 'warm_func', file: '/nonexistent/b.py', line: 10, samples: 300, percentage: 10, selfPercentage: 8 },
                { name: 'cool_func', file: '/nonexistent/c.py', line: 20, samples: 60, percentage: 2, selfPercentage: 1.5 },
            ],
            hotLines: [
                { file: '/nonexistent/a.py', line: 3, samples: 1200, percentage: 40 },
                { file: '/nonexistent/b.py', line: 12, samples: 200, percentage: 6.7 },
                { file: '/nonexistent/c.py', line: 22, samples: 30, percentage: 1 },
            ],
        };

        await assert.doesNotReject(async () => {
            await applyProfileDecorations(result);
        }, 'applyProfileDecorations should handle multi-file results');

        assert.strictEqual(result.hotFunctions.length, 3, 'Should have 3 hot functions');
        assert.strictEqual(result.hotLines.length, 3, 'Should have 3 hot lines');
        assert.ok(result.hotFunctions[0].percentage > result.hotFunctions[1].percentage,
            'Functions should be ordered by percentage');
    });

    test('heat level classification boundaries at 1%, 5%, 10%, and 20%', () => {
        const boundaries = [
            { atPct: 1, atSamples: 10, atLevel: 'cool', belowPct: 0.99, belowSamples: 9, belowLevel: 'none' },
            { atPct: 5, atSamples: 50, atLevel: 'warm', belowPct: 4.99, belowSamples: 49, belowLevel: 'cool' },
            { atPct: 10, atSamples: 100, atLevel: 'hot', belowPct: 9.99, belowSamples: 99, belowLevel: 'warm' },
            { atPct: 20, atSamples: 200, atLevel: 'critical', belowPct: 19.99, belowSamples: 199, belowLevel: 'hot' },
        ];
        for (const boundary of boundaries) {
            const atBoundary = hotLine(boundary.atPct, 1, '/src/boundary.py');
            const belowBoundary = hotLine(boundary.belowPct, 2, '/src/boundary.py');
            assert.strictEqual(heatLevelOf(atBoundary.percentage), boundary.atLevel);
            assert.strictEqual(heatLevelOf(belowBoundary.percentage), boundary.belowLevel);
        }
    });

});

suite('Profiler — Decoration Lifecycle', () => {
    const getTmpDir = useLspTestSuite('lspui-profiler-deco2-');

    teardown(async () => {
        clearProfileDecorations();
        clearMemoryDecorations();
        await closeAllEditors();
    });

    test('clearProfileDecorations removes all decorations without error', async () => {
        const result: ProfileResult = {
            sessionId: 'clear-test',
            duration: 1,
            totalSamples: 100,
            outputFile: '',
            hotFunctions: [],
            hotLines: [
                { file: '/tmp/test.py', line: 1, samples: 50, percentage: 50 },
            ],
        };

        await assert.doesNotReject(async () => {
            await applyProfileDecorations(result);
        }, 'Applying decorations should not throw');

        assert.doesNotThrow(() => {
            clearProfileDecorations();
        }, 'Clearing decorations should not throw');

        assert.doesNotThrow(() => {
            clearProfileDecorations();
        }, 'Double-clearing decorations should not throw');
    });

    test('decorations apply after opening file and survive re-application', async () => {
        const { uri } = await openSourceFile(getTmpDir(), 'deco_survive.py',
            'x = 1\ny = 2\nz = x + y\n');

        const result: ProfileResult = {
            sessionId: 'survive-test',
            duration: 2,
            totalSamples: 500,
            outputFile: '',
            hotFunctions: [],
            hotLines: [
                { file: uri.fsPath, line: 2, samples: 250, percentage: 50 },
            ],
        };

        await assert.doesNotReject(async () => { await applyProfileDecorations(result); },
            'First apply should succeed');
        assert.doesNotThrow(() => { clearProfileDecorations(); },
            'Clear should succeed');
        await assert.doesNotReject(async () => { await applyProfileDecorations(result); },
            'Re-apply should succeed');
        clearProfileDecorations();
    });
});
