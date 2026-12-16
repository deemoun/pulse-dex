// SPDX-License-Identifier: GPL-3.0-only
import demo.Recovery;

public final class Verify {
    private static void check(boolean ok) {
        if (!ok) throw new AssertionError();
    }
    public static void main(String[] args) {
        for (int n : new int[]{-2, 0, 1, 4, 100, 1000}) {
            check(Recovery.sum(n) == (n < 0 ? 0 : n * (n - 1) / 2));
            check(Recovery.twice(n) == n * 2);
            check(Recovery.stringify(n).equals(Integer.toString(n)));
        }
        check(Recovery.parse("123") == 123);
        check(Recovery.parse("abc") == -1);
        check(Recovery.parse(null) == -1);
        StringBuilder trace = new StringBuilder();
        Recovery.cleanup(() -> trace.append('A'), () -> trace.append('B'));
        check(trace.toString().equals("AB"));
        RuntimeException problem = new RuntimeException();
        try {
            Recovery.cleanup(() -> { throw problem; }, () -> trace.append('C'));
            throw new AssertionError();
        } catch (RuntimeException e) {
            check(e == problem && trace.toString().equals("ABC"));
        }
        Object lock = new Object();
        Recovery.locked(lock, () -> {
            check(Thread.holdsLock(lock));
            trace.append('D');
        });
        check(!Thread.holdsLock(lock) && trace.toString().equals("ABCD"));
        try {
            Recovery.locked(lock, () -> { check(Thread.holdsLock(lock)); throw problem; });
            throw new AssertionError();
        } catch (RuntimeException e) {
            check(e == problem && !Thread.holdsLock(lock));
        }
        check(Recovery.high(Float.NaN, 1f) == 1);
        check(Recovery.high(0f, -0f) == 0);
        check(Recovery.high(-1f, 1f) == -1);
        check(Recovery.low(1d, Double.NaN) == -1);
        check(Recovery.low(-0d, 0d) == 0);
        check(Recovery.low(2d, 1d) == 1);
        for (boolean a : new boolean[]{false, true}) {
            for (boolean b : new boolean[]{false, true}) {
                int[] calls = {0};
                Recovery.either(a, b, () -> calls[0]++);
                check(calls[0] == ((a || b) ? 1 : 0));
            }
        }
        System.out.println("All nine methods passed");
    }
}
