// Loaded into vim, against a race in vim 9.2 (src/ui.c, inchar_loop): a check
// for more input with a wait of 0 ms computes `0 - elapsed`, and when 1 ms
// passes right there the result is -1, which means "wait for ever". vim then
// sits with a typed letter that it has not drawn. A real processor passes that
// spot in microseconds; the emulated one was caught in about 1 key of 100.
//
// vim waits for ever on purpose only after a timed wait that ran out
// ('updatetime'). An endless wait after anything else is the race, and becomes
// the check that was meant.
#define _GNU_SOURCE
#include <stdlib.h>
#include <sys/select.h>

static int ran_out;

int select(int count, fd_set *in, fd_set *out, fd_set *other, struct timeval *wait) {
  struct timeval none = {0, 0};
  int meant = wait != NULL || ran_out;
  int timed = wait != NULL && (wait->tv_sec > 0 || wait->tv_usec > 0);
  struct timespec left;
  struct timeval *limit = meant ? wait : &none;
  if (limit != NULL) {
    left.tv_sec = limit->tv_sec;
    left.tv_nsec = limit->tv_usec * 1000L;
  }
  int ready = pselect(count, in, out, other, limit != NULL ? &left : NULL, NULL);
  if (ready != 0) {
    ran_out = 0;
  } else if (timed) {
    ran_out = 1;
  }
  return ready;
}

// The programs that vim starts run without it.
__attribute__((constructor)) static void once(void) { unsetenv("LD_PRELOAD"); }
