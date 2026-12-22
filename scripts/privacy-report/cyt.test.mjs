// Reading Cover Your Tracks' results page as data.
import assert from 'node:assert/strict';
import test from 'node:test';
import { cleanSummary, cleanVerdict, parseCytRead, parseRow } from './lib/cyt.mjs';

const block = (name, value, bits, oneIn) => `${name}\n${value}\n\nWHAT IS THIS?\n\nText.\n\nHOW IS THIS USED IN YOUR FINGERPRINT?\n\nText.\n\nBits of identifying information: ${bits}\nOne in x browsers have this value: ${oneIn}`;

test('a detailed-results block gives name, value, bits and one-in-x', () => {
  assert.deepEqual(parseRow(block('SCREEN SIZE AND COLOR DEPTH', '1464x1068x24', '17.27', '157721.0')), { name: 'SCREEN SIZE AND COLOR DEPTH', value: '1464x1068x24', bits: 17.27, oneIn: 157721 });
  assert.deepEqual(parseRow(block('AD BLOCKER USED', 'no javascript', '-0.0', '1.0')).bits, 0);
  assert.equal(parseRow('USER AGENT\nx'), null);
});

test('verdicts lose their symbol and start with a capital', () => {
  assert.equal(cleanVerdict('◕ your browser has a randomized fingerprint'), 'Your browser has a randomized fingerprint');
  assert.equal(cleanSummary('you have strong protection against Web tracking.'), 'Strong protection against Web tracking');
  assert.equal(cleanSummary('Our tests indicate that you have some protection against Web tracking.'), 'Some protection against Web tracking');
});

test('a finished page becomes the report record; an unfinished one is marked not done', () => {
  const read = {
    done: true,
    summary: 'you have strong protection against Web tracking.',
    statuses: [
      { id: 'ad_status', text: 'Yes' },
      { id: 'tracker_status', text: 'Yes' },
      { id: 'fp_status', text: '◕ your browser has a randomized fingerprint' },
      { id: 'dnt_status', text: 'No' },
    ],
    fingerprintText: 'Your browser fingerprint has been randomized among the 315,442 tested in the past 45 days. Currently, we estimate that your browser has a fingerprint that conveys 17.27 bits of identifying information.',
    rows: [block('LANGUAGE', 'en-US', '0.94', '1.92'), block('LANGUAGE', 'en-US', '0.94', '1.92'), 'Browser Characteristics'],
  };
  assert.deepEqual(parseCytRead(read), {
    done: true,
    summary: 'you have strong protection against Web tracking.',
    verdicts: { overall: 'Strong protection against Web tracking', ads: 'Yes', trackers: 'Yes', fingerprint: 'Your browser has a randomized fingerprint' },
    sampleSize: 315442,
    sampleDays: 45,
    totalBits: 17.27,
    rows: [{ name: 'LANGUAGE', value: 'en-US', bits: 0.94, oneIn: 1.92 }],
  });
  assert.equal(parseCytRead({ done: false }).done, false);
  assert.equal(parseCytRead(null).verdicts, null);
});
