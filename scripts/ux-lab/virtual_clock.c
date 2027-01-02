// A virtual clock for the UX lab: every thread of the app under test runs in
// simulated time, one at a time and in a repeatable order.
//
// Loaded with LD_PRELOAD into the lab process only; the app's code and its
// ordinary test binary are not changed. A thread that would block (a futex, a
// sleep, a socket read with or without a timeout) hands the turn to the next
// thread that can run. When none can, the clock jumps to the earliest
// deadline. The app's own waits (8 to 33 ms in the live input path) therefore
// keep their length in simulated time and cost no real time.
//
// Threads made while a bypass is on (software Vulkan) stay outside: they run
// in real time and never take a turn. The lab switches the bypass with a
// sleep of a marked length, so that the app crate needs no unsafe code.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/futex.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>

#define NS 1000000000ull
#define NEVER UINT64_MAX
#define MAX_THREADS 512
#define MAX_FDS 4096
#define BYPASS_ON 999999001l
#define BYPASS_OFF 999999002l
// 2026-12-24 00:00:00 UTC, unless UX_CLOCK_EPOCH says otherwise.
#define DEFAULT_EPOCH 1798070400ull

enum state { FREE, READY, WAIT, DONE };

struct thread {
  enum state state;
  uint64_t ready_at;  // turn order among ready threads
  uint64_t deadline;  // virtual, NEVER without one
  void *futex;        // the word a futex wait is on
  uint32_t bitset;
  struct pollfd *fds;  // the descriptors a read or poll waits for
  nfds_t nfds;
  int join;  // the thread index a join waits for, or -1
  int timed_out;
  int baton;  // real futex word: 1 when this thread has the turn
  pthread_t handle;
  int detached;
};

static struct thread threads[MAX_THREADS];
static int thread_count;
static uint64_t now_ns = 1000 * NS;  // monotonic time at start
static uint64_t epoch_ns = DEFAULT_EPOCH * NS;
static uint64_t order;
static uint64_t random_state = 0x9e3779b97f4a7c15ull;
static uint64_t receive_timeout[MAX_FDS];  // ns, 0 for none
static int enabled;
static int touched = 1;  // somebody used a descriptor since they were looked at
static __thread int self = -1;  // index in `threads`; -1 is unmanaged
static __thread int bypass;

static int (*real_pthread_create)(pthread_t *, const pthread_attr_t *,
                                  void *(*)(void *), void *);
static int (*real_pthread_join)(pthread_t, void **);
static int (*real_pthread_detach)(pthread_t);
static int (*real_setsockopt)(int, int, int, const void *, socklen_t);

static long raw(long n, long a, long b, long c, long d, long e, long f) {
  long result;
  register long r10 __asm__("r10") = d;
  register long r8 __asm__("r8") = e;
  register long r9 __asm__("r9") = f;
  __asm__ volatile("syscall"
                   : "=a"(result)
                   : "a"(n), "D"(a), "S"(b), "d"(c), "r"(r10), "r"(r8), "r"(r9)
                   : "rcx", "r11", "memory");
  return result;
}

static long checked(long result) {
  if (result < 0 && result > -4096) {
    errno = (int)-result;
    return -1;
  }
  return result;
}

static int managed(void) { return enabled && self >= 0 && !bypass; }

static void baton_wait(struct thread *t) {
  while (__atomic_load_n(&t->baton, __ATOMIC_ACQUIRE) == 0)
    raw(SYS_futex, (long)&t->baton, FUTEX_WAIT_PRIVATE, 0, 0, 0, 0);
  __atomic_store_n(&t->baton, 0, __ATOMIC_RELEASE);
}

static void baton_give(struct thread *t) {
  __atomic_store_n(&t->baton, 1, __ATOMIC_RELEASE);
  raw(SYS_futex, (long)&t->baton, FUTEX_WAKE_PRIVATE, 1, 0, 0, 0);
}

static void make_ready(struct thread *t, int timed_out) {
  t->state = READY;
  t->ready_at = order++;
  t->timed_out = timed_out;
}

static void report_stall(void) {
  char line[256];
  int length = snprintf(line, sizeof line,
                        "ux clock: every thread waits without a deadline\n");
  raw(SYS_write, 2, (long)line, length, 0, 0, 0);
  for (int i = 0; i < thread_count; i++) {
    struct thread *t = &threads[i];
    if (t->state != WAIT) continue;
    length = snprintf(line, sizeof line, "  thread %d futex=%p fds=%lu join=%d\n",
                      i, t->futex, (unsigned long)t->nfds, t->join);
    raw(SYS_write, 2, (long)line, length, 0, 0, 0);
  }
  abort();
}

// Marks waiting threads whose descriptors have something for them: with one
// call for all, and only after somebody touched a descriptor. Whoever waits
// looked just before and found nothing.
static void check_descriptors(void) {
  static struct pollfd all[MAX_FDS];
  if (!touched) return;
  touched = 0;
  nfds_t count = 0;
  for (int i = 0; i < thread_count; i++) {
    struct thread *t = &threads[i];
    if (t->state != WAIT || t->nfds == 0) continue;
    if (count + t->nfds > MAX_FDS) report_stall();
    memcpy(&all[count], t->fds, t->nfds * sizeof *all);
    count += t->nfds;
  }
  if (!count || raw(SYS_poll, (long)all, (long)count, 0, 0, 0, 0) <= 0) return;
  struct pollfd *next = all;
  for (int i = 0; i < thread_count; i++) {
    struct thread *t = &threads[i];
    if (t->state != WAIT || t->nfds == 0) continue;
    int found = 0;
    for (nfds_t fd = 0; fd < t->nfds; fd++) found |= next[fd].revents;
    next += t->nfds;
    if (found) make_ready(t, 0);
  }
}

static struct thread *next_thread(void) {
  int stalls = 0;
  for (;;) {
    check_descriptors();
    struct thread *best = NULL;
    for (int i = 0; i < thread_count; i++) {
      struct thread *t = &threads[i];
      if (t->state == READY && (!best || t->ready_at < best->ready_at)) best = t;
    }
    if (best) return best;
    struct thread *due = NULL;
    for (int i = 0; i < thread_count; i++) {
      struct thread *t = &threads[i];
      if (t->state == WAIT && t->deadline != NEVER &&
          (!due || t->deadline < due->deadline))
        due = t;
    }
    if (due) {
      if (due->deadline > now_ns) now_ns = due->deadline;
      make_ready(due, 1);
      continue;
    }
    // Only something outside the simulation can still wake a descriptor.
    if (++stalls > 5000) report_stall();
    touched = 1;
    struct timespec real = {0, 1000000};
    raw(SYS_nanosleep, (long)&real, 0, 0, 0, 0, 0);
  }
}

// Gives the turn away; returns when this thread has it again.
static void yield_turn(void) {
  struct thread *me = &threads[self];
  struct thread *next = next_thread();
  if (next == me) {
    me->state = READY;
    return;
  }
  baton_give(next);
  baton_wait(me);
}

// Blocks this thread until a wake, a readable descriptor or `deadline`.
// Returns 1 when the deadline passed first.
static int wait_until(uint64_t deadline) {
  struct thread *me = &threads[self];
  me->deadline = deadline;
  me->timed_out = 0;
  me->state = WAIT;
  yield_turn();
  me->deadline = NEVER;
  me->futex = NULL;
  me->nfds = 0;
  me->join = -1;
  return me->timed_out;
}

static uint64_t from_timespec(const struct timespec *t) {
  return (uint64_t)t->tv_sec * NS + (uint64_t)t->tv_nsec;
}

__attribute__((constructor)) static void start(void) {
  real_pthread_create = dlsym(RTLD_NEXT, "pthread_create");
  real_pthread_join = dlsym(RTLD_NEXT, "pthread_join");
  real_pthread_detach = dlsym(RTLD_NEXT, "pthread_detach");
  real_setsockopt = dlsym(RTLD_NEXT, "setsockopt");
  const char *seed = getenv("UX_CLOCK_SEED");
  if (seed) random_state ^= strtoull(seed, NULL, 10) * 0xbf58476d1ce4e5b9ull;
  const char *epoch = getenv("UX_CLOCK_EPOCH");
  if (epoch) epoch_ns = strtoull(epoch, NULL, 10) * NS;
  threads[0].state = READY;
  threads[0].deadline = NEVER;
  threads[0].join = -1;
  threads[0].handle = pthread_self();
  thread_count = 1;
  self = 0;
  enabled = 1;
}

// Time.

int clock_gettime(clockid_t clock, struct timespec *out) {
  if (!managed() || clock == CLOCK_PROCESS_CPUTIME_ID ||
      clock == CLOCK_THREAD_CPUTIME_ID)
    return (int)checked(raw(SYS_clock_gettime, clock, (long)out, 0, 0, 0, 0));
  now_ns += 40;  // a loop that only reads the clock still ends
  uint64_t value = now_ns;
  if (clock == CLOCK_REALTIME || clock == CLOCK_REALTIME_COARSE)
    value = epoch_ns + (now_ns - 1000 * NS);
  out->tv_sec = (time_t)(value / NS);
  out->tv_nsec = (long)(value % NS);
  return 0;
}

int gettimeofday(struct timeval *restrict out, void *restrict zone) {
  (void)zone;
  struct timespec t;
  if (clock_gettime(CLOCK_REALTIME, &t)) return -1;
  out->tv_sec = t.tv_sec;
  out->tv_usec = t.tv_nsec / 1000;
  return 0;
}

time_t time(time_t *out) {
  struct timespec t;
  if (clock_gettime(CLOCK_REALTIME, &t)) return -1;
  if (out) *out = t.tv_sec;
  return t.tv_sec;
}

int nanosleep(const struct timespec *want, struct timespec *left) {
  if (enabled && self >= 0 && want->tv_sec == 0 && want->tv_nsec == BYPASS_ON) {
    bypass = 1;
    return 0;
  }
  if (enabled && self >= 0 && want->tv_sec == 0 && want->tv_nsec == BYPASS_OFF) {
    bypass = 0;
    return 0;
  }
  if (!managed())
    return (int)checked(raw(SYS_nanosleep, (long)want, (long)left, 0, 0, 0, 0));
  wait_until(now_ns + from_timespec(want));
  return 0;
}

int clock_nanosleep(clockid_t clock, int flags, const struct timespec *want,
                    struct timespec *left) {
  if (!(flags & TIMER_ABSTIME)) return nanosleep(want, left) ? errno : 0;
  if (!managed())
    return (int)-raw(SYS_clock_nanosleep, clock, flags, (long)want, (long)left, 0, 0);
  uint64_t at = from_timespec(want);
  if (clock == CLOCK_REALTIME) at = at - epoch_ns + 1000 * NS;
  if (at > now_ns) wait_until(at);
  return 0;
}

int usleep(useconds_t us) {
  struct timespec t = {us / 1000000, (long)(us % 1000000) * 1000};
  return nanosleep(&t, NULL);
}

int sched_yield(void) {
  if (!managed()) return (int)checked(raw(SYS_sched_yield, 0, 0, 0, 0, 0, 0));
  now_ns += 1000;
  make_ready(&threads[self], 0);
  yield_turn();
  return 0;
}

// Randomness: hash seeds and ids repeat with the run's seed.

static void fill_random(unsigned char *out, size_t length) {
  for (size_t i = 0; i < length; i++) {
    random_state ^= random_state << 13;
    random_state ^= random_state >> 7;
    random_state ^= random_state << 17;
    out[i] = (unsigned char)(random_state >> 32);
  }
}

ssize_t getrandom(void *out, size_t length, unsigned flags) {
  if (!managed())
    return checked(raw(SYS_getrandom, (long)out, (long)length, flags, 0, 0, 0));
  fill_random(out, length);
  return (ssize_t)length;
}

// Futexes: Rust's Mutex, Condvar, channels and thread parking.

static long futex_wait(uint32_t *word, uint32_t expected, uint64_t deadline,
                       uint32_t bitset) {
  if (__atomic_load_n(word, __ATOMIC_ACQUIRE) != expected) {
    errno = EAGAIN;
    return -1;
  }
  struct thread *me = &threads[self];
  me->futex = word;
  me->bitset = bitset;
  if (wait_until(deadline)) {
    errno = ETIMEDOUT;
    return -1;
  }
  return 0;
}

static long futex_wake(uint32_t *word, int count, uint32_t bitset) {
  int woken = 0;
  while (woken < count) {
    // The longest waiter first: the order of the index is the start order.
    struct thread *first = NULL;
    for (int i = 0; i < thread_count && !first; i++)
      if (threads[i].state == WAIT && threads[i].futex == word &&
          (threads[i].bitset & bitset))
        first = &threads[i];
    if (!first) break;
    make_ready(first, 0);
    woken++;
  }
  return woken;
}

long syscall(long number, ...) {
  va_list args;
  va_start(args, number);
  long a[6];
  for (int i = 0; i < 6; i++) a[i] = va_arg(args, long);
  va_end(args);
  if (managed() && number == SYS_futex) {
    int op = (int)a[1] & FUTEX_CMD_MASK;
    const struct timespec *limit = (const struct timespec *)a[3];
    if (op == FUTEX_WAIT)
      return futex_wait((uint32_t *)a[0], (uint32_t)a[2],
                        limit ? now_ns + from_timespec(limit) : NEVER,
                        FUTEX_BITSET_MATCH_ANY);
    if (op == FUTEX_WAIT_BITSET) {
      uint64_t deadline = NEVER;
      if (limit) {
        deadline = from_timespec(limit);
        if (a[1] & FUTEX_CLOCK_REALTIME)
          deadline = deadline - epoch_ns + 1000 * NS;
      }
      return futex_wait((uint32_t *)a[0], (uint32_t)a[2], deadline, (uint32_t)a[5]);
    }
    if (op == FUTEX_WAKE)
      return futex_wake((uint32_t *)a[0], (int)a[2], FUTEX_BITSET_MATCH_ANY);
    if (op == FUTEX_WAKE_BITSET)
      return futex_wake((uint32_t *)a[0], (int)a[2], (uint32_t)a[5]);
  }
  if (managed() && number == SYS_getrandom) {
    fill_random((unsigned char *)a[0], (size_t)a[1]);
    return a[1];
  }
  touched = 1;
  return checked(raw(number, a[0], a[1], a[2], a[3], a[4], a[5]));
}

// Threads.

struct launch {
  void *(*body)(void *);
  void *argument;
  int index;
};

static void finish(void *index) {
  struct thread *me = &threads[(long)index];
  me->state = me->detached ? FREE : DONE;
  for (int i = 0; i < thread_count; i++)
    if (threads[i].state == WAIT && threads[i].join == (long)index)
      make_ready(&threads[i], 0);
  struct thread *next = next_thread();
  self = -1;
  baton_give(next);
}

static void *run_thread(void *argument) {
  struct launch launch = *(struct launch *)argument;
  free(argument);
  self = launch.index;
  baton_wait(&threads[self]);
  void *result;
  pthread_cleanup_push(finish, (void *)(long)launch.index);
  result = launch.body(launch.argument);
  pthread_cleanup_pop(1);
  return result;
}

int pthread_create(pthread_t *out, const pthread_attr_t *attributes,
                   void *(*body)(void *), void *argument) {
  if (!managed()) return real_pthread_create(out, attributes, body, argument);
  int index = 0;
  while (index < thread_count && threads[index].state != FREE) index++;
  if (index == MAX_THREADS) return EAGAIN;
  struct launch *launch = malloc(sizeof *launch);
  if (!launch) return EAGAIN;
  *launch = (struct launch){body, argument, index};
  threads[index] = (struct thread){.deadline = NEVER, .join = -1};
  int failed = real_pthread_create(out, attributes, run_thread, launch);
  if (failed) {
    free(launch);
    return failed;
  }
  threads[index].handle = *out;
  if (index == thread_count) thread_count++;
  make_ready(&threads[index], 0);
  return 0;
}

int pthread_join(pthread_t handle, void **result) {
  if (managed())
    for (int i = 0; i < thread_count; i++) {
      if (threads[i].state == FREE || !pthread_equal(threads[i].handle, handle))
        continue;
      if (threads[i].state != DONE) {
        threads[self].join = i;
        wait_until(NEVER);
      }
      int failed = real_pthread_join(handle, result);
      threads[i].state = FREE;
      return failed;
    }
  return real_pthread_join(handle, result);
}

int pthread_detach(pthread_t handle) {
  if (managed())
    for (int i = 0; i < thread_count; i++) {
      if (threads[i].state == FREE || !pthread_equal(threads[i].handle, handle))
        continue;
      threads[i].detached = 1;
      if (threads[i].state == DONE) threads[i].state = FREE;
      break;
    }
  return real_pthread_detach(handle);
}

// Descriptors.

int setsockopt(int fd, int level, int name, const void *value, socklen_t length) {
  if (level == SOL_SOCKET && name == SO_RCVTIMEO && fd >= 0 && fd < MAX_FDS &&
      length >= sizeof(struct timeval)) {
    const struct timeval *t = value;
    receive_timeout[fd] = (uint64_t)t->tv_sec * NS + (uint64_t)t->tv_usec * 1000;
  }
  return real_setsockopt(fd, level, name, value, length);
}

static int waits_for_data(int fd) {
  struct stat info;
  if (fstat(fd, &info) || S_ISREG(info.st_mode) || S_ISDIR(info.st_mode)) return 0;
  return !(fcntl(fd, F_GETFL) & O_NONBLOCK);
}

// Returns -1 with EAGAIN when the descriptor's receive timeout passed.
static int wait_for(int fd, short events) {
  struct pollfd wanted = {.fd = fd, .events = events};
  if (raw(SYS_poll, (long)&wanted, 1, 0, 0, 0, 0) != 0) return 0;
  uint64_t limit = 0;
  if (events == POLLIN && fd >= 0 && fd < MAX_FDS) limit = receive_timeout[fd];
  threads[self].fds = &wanted;
  threads[self].nfds = 1;
  if (wait_until(limit ? now_ns + limit : NEVER)) {
    errno = EAGAIN;
    return -1;
  }
  return 0;
}

// A system call on a descriptor: afterwards another one may be ready.
static long used(long result) {
  touched = 1;
  return checked(result);
}

#define BEFORE_READ(fd)                                                \
  if (managed() && waits_for_data(fd) && wait_for(fd, POLLIN)) return -1
#define BEFORE_WRITE(fd)                                               \
  if (managed() && waits_for_data(fd) && wait_for(fd, POLLOUT)) return -1

ssize_t read(int fd, void *out, size_t length) {
  BEFORE_READ(fd);
  return used(raw(SYS_read, fd, (long)out, (long)length, 0, 0, 0));
}
ssize_t readv(int fd, const struct iovec *parts, int count) {
  BEFORE_READ(fd);
  return used(raw(SYS_readv, fd, (long)parts, count, 0, 0, 0));
}
ssize_t recvfrom(int fd, void *restrict out, size_t length, int flags,
                 struct sockaddr *restrict from, socklen_t *restrict size) {
  if (!(flags & MSG_DONTWAIT)) BEFORE_READ(fd);
  return used(raw(SYS_recvfrom, fd, (long)out, (long)length, flags, (long)from,
                  (long)size));
}
ssize_t recv(int fd, void *out, size_t length, int flags) {
  return recvfrom(fd, out, length, flags, NULL, NULL);
}
ssize_t recvmsg(int fd, struct msghdr *message, int flags) {
  if (!(flags & MSG_DONTWAIT)) BEFORE_READ(fd);
  return used(raw(SYS_recvmsg, fd, (long)message, flags, 0, 0, 0));
}
ssize_t write(int fd, const void *data, size_t length) {
  BEFORE_WRITE(fd);
  return used(raw(SYS_write, fd, (long)data, (long)length, 0, 0, 0));
}
ssize_t writev(int fd, const struct iovec *parts, int count) {
  BEFORE_WRITE(fd);
  return used(raw(SYS_writev, fd, (long)parts, count, 0, 0, 0));
}
ssize_t sendto(int fd, const void *data, size_t length, int flags,
               const struct sockaddr *to, socklen_t size) {
  if (!(flags & MSG_DONTWAIT)) BEFORE_WRITE(fd);
  return used(raw(SYS_sendto, fd, (long)data, (long)length, flags, (long)to, size));
}
ssize_t send(int fd, const void *data, size_t length, int flags) {
  return sendto(fd, data, length, flags, NULL, 0);
}
ssize_t sendmsg(int fd, const struct msghdr *message, int flags) {
  if (!(flags & MSG_DONTWAIT)) BEFORE_WRITE(fd);
  return used(raw(SYS_sendmsg, fd, (long)message, flags, 0, 0, 0));
}
int shutdown(int fd, int how) {
  return (int)used(raw(SYS_shutdown, fd, how, 0, 0, 0, 0));
}
int close(int fd) { return (int)used(raw(SYS_close, fd, 0, 0, 0, 0, 0)); }
int connect(int fd, const struct sockaddr *to, socklen_t size) {
  return (int)used(raw(SYS_connect, fd, (long)to, size, 0, 0, 0));
}
int epoll_ctl(int epoll, int act, int fd, struct epoll_event *event) {
  return (int)used(raw(SYS_epoll_ctl, epoll, act, fd, (long)event, 0, 0));
}

static int virtual_poll(struct pollfd *fds, nfds_t count, uint64_t deadline) {
  int ready = (int)raw(SYS_poll, (long)fds, (long)count, 0, 0, 0, 0);
  if (ready != 0) return (int)checked(ready);
  threads[self].fds = fds;
  threads[self].nfds = count;
  if (wait_until(deadline)) return 0;
  return (int)checked(raw(SYS_poll, (long)fds, (long)count, 0, 0, 0, 0));
}

int poll(struct pollfd *fds, nfds_t count, int timeout) {
  if (!managed() || timeout == 0)
    return (int)checked(raw(SYS_poll, (long)fds, (long)count, timeout, 0, 0, 0));
  return virtual_poll(fds, count,
                      timeout < 0 ? NEVER : now_ns + (uint64_t)timeout * 1000000);
}

int ppoll(struct pollfd *fds, nfds_t count, const struct timespec *limit,
          const sigset_t *mask) {
  if (!managed())
    return (int)checked(
        raw(SYS_ppoll, (long)fds, (long)count, (long)limit, (long)mask, 8, 0));
  return virtual_poll(fds, count, limit ? now_ns + from_timespec(limit) : NEVER);
}

int epoll_wait(int epoll, struct epoll_event *events, int count, int timeout) {
  if (!managed() || timeout == 0)
    return (int)checked(raw(SYS_epoll_wait, epoll, (long)events, count, timeout, 0, 0));
  int ready = (int)raw(SYS_epoll_wait, epoll, (long)events, count, 0, 0, 0);
  if (ready != 0) return (int)checked(ready);
  struct pollfd wanted = {.fd = epoll, .events = POLLIN};
  threads[self].fds = &wanted;
  threads[self].nfds = 1;
  if (wait_until(timeout < 0 ? NEVER : now_ns + (uint64_t)timeout * 1000000)) return 0;
  return (int)checked(raw(SYS_epoll_wait, epoll, (long)events, count, 0, 0, 0));
}
