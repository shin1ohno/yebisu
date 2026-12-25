// The server's side of one terminal, inside the small Linux: it owns the
// pseudo terminal, starts the shell in it and carries bytes to and from the
// page over one virtio console. It also reports what Herdr 2 reports beside
// the output: the foreground program's name, and the tty's ECHO/ICANON flags.
//
// Both directions carry messages: one type byte, a 16-bit little-endian
// length, then the payload.
//   page -> agent   'i' the bytes of one key   'a' an answer to a program
//                   'w' cols rows (2 x u16)
//                   'r' cols rows epoch (u16 u16 u32): new session
//   agent -> page   'o' program output
//                   's' echo canon name...   (sent before the output it
//                       belongs to, and only when it changed)
//                   'n' a new session starts here
//                   'd' count (u32): the programs have done all they can
//                       with the first `count` keys of the session
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pty.h>
#include <sched.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

enum { MAX_PAYLOAD = 16384, STATE_POLL_MS = 25, STATE_POLLS = 40 };

static int wire = -1;
static int master = -1;
static pid_t child = -1;
static unsigned char last_state[64];
static size_t last_state_len;
static uint32_t keys;
static int ask_idle = -1;
static int hear_idle = -1;

static void put_all(int fd, const unsigned char *data, size_t len) {
  while (len > 0) {
    ssize_t wrote = write(fd, data, len);
    if (wrote > 0) {
      data += wrote;
      len -= (size_t)wrote;
    } else if (wrote < 0 && errno != EINTR && errno != EAGAIN) {
      return;
    }
  }
}

static void send_message(unsigned char type, const unsigned char *data, size_t len) {
  static unsigned char out[MAX_PAYLOAD + 3];
  if (len > MAX_PAYLOAD) return;
  out[0] = type;
  out[1] = (unsigned char)(len & 0xff);
  out[2] = (unsigned char)(len >> 8);
  memcpy(out + 3, data, len);
  put_all(wire, out, len + 3);
}

// The foreground process group leader's name and the line discipline's flags.
static void report_state(void) {
  unsigned char state[64];
  size_t len = 2;
  struct termios tio;
  if (master < 0 || tcgetattr(master, &tio) != 0) return;
  state[0] = (tio.c_lflag & ECHO) ? 1 : 0;
  state[1] = (tio.c_lflag & ICANON) ? 1 : 0;
  pid_t group = tcgetpgrp(master);
  if (group > 0) {
    char path[32];
    snprintf(path, sizeof path, "/proc/%d/comm", (int)group);
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd >= 0) {
      ssize_t got = read(fd, state + 2, sizeof state - 2);
      close(fd);
      if (got > 0) len += (size_t)got - (state[1 + got] == '\n' ? 1 : 0);
    }
  }
  if (len == last_state_len && memcmp(state, last_state, len) == 0) return;
  memcpy(last_state, state, len);
  last_state_len = len;
  send_message('s', state, len);
}

// Waits until this is the only process that wants the processor, twice in a
// row: the kernel's own workers carry a key to the program in between.
static void wait_alone(void) {
  int fd = open("/proc/loadavg", O_RDONLY | O_CLOEXEC);
  if (fd < 0) return;
  for (int alone = 0; alone < 2;) {
    char text[64];
    ssize_t got = pread(fd, text, sizeof text - 1, 0);
    if (got <= 0) break;
    text[got] = '\0';
    // "0.00 0.00 0.00 1/45 118": the fourth number counts who wants to run.
    int runnable = 0;
    sscanf(text, "%*s %*s %*s %d/", &runnable);
    alone = runnable <= 1 ? alone + 1 : 0;
    sched_yield();
  }
  close(fd);
}

// A process that hardly gets the processor while others want it sends back
// what it reads: then the programs have finished with the key before it.
static void start_idler(void) {
  int ask[2], hear[2];
  if (pipe2(ask, O_CLOEXEC) != 0 || pipe2(hear, O_CLOEXEC | O_NONBLOCK) != 0) return;
  if (fork() == 0) {
    struct sched_param none = {0};
    uint32_t count;
    sched_setscheduler(0, SCHED_IDLE, &none);
    while (read(ask[0], &count, sizeof count) == (ssize_t)sizeof count) {
      wait_alone();
      put_all(hear[1], (const unsigned char *)&count, sizeof count);
    }
    _exit(0);
  }
  ask_idle = ask[1];
  hear_idle = hear[0];
}

static void set_size(unsigned cols, unsigned rows) {
  struct winsize size = {.ws_row = (unsigned short)rows, .ws_col = (unsigned short)cols};
  if (master >= 0) ioctl(master, TIOCSWINSZ, &size);
}

static void stop_session(void) {
  if (child > 0) {
    // The whole session: a full-screen program must not outlive its shell.
    pid_t group = master >= 0 ? tcgetpgrp(master) : -1;
    if (group > 0) kill(-group, SIGKILL);
    kill(-child, SIGKILL);
    kill(child, SIGKILL);
    waitpid(child, NULL, 0);
  }
  if (master >= 0) close(master);
  master = -1;
  child = -1;
  last_state_len = 0;
}

static void start_session(unsigned cols, unsigned rows) {
  struct winsize size = {.ws_row = (unsigned short)rows, .ws_col = (unsigned short)cols};
  stop_session();
  child = forkpty(&master, NULL, NULL, &size);
  if (child == 0) {
    close(wire);
    if (chdir("/home/you") != 0) _exit(126);
    execl("/bin/bash", "bash", (char *)NULL);
    _exit(127);
  }
  if (child > 0) {
    fcntl(master, F_SETFD, FD_CLOEXEC);
    fcntl(master, F_SETFL, fcntl(master, F_GETFL) | O_NONBLOCK);
  }
}

static unsigned word(const unsigned char *at) { return at[0] | (unsigned)at[1] << 8; }

static void receive(unsigned char type, const unsigned char *data, size_t len) {
  if (type == 'a' && master >= 0) {
    put_all(master, data, len);
  } else if (type == 'i' && master >= 0) {
    put_all(master, data, len);
    keys++;
    put_all(ask_idle, (const unsigned char *)&keys, sizeof keys);
  } else if (type == 'w' && len == 4) {
    set_size(word(data), word(data + 2));
  } else if (type == 'r' && len == 8) {
    uint32_t epoch = word(data + 4) | (uint32_t)word(data + 6) << 16;
    struct timeval now = {.tv_sec = (time_t)epoch};
    settimeofday(&now, NULL);
    keys = 0;
    stop_session();
    send_message('n', data, 0);
    start_session(word(data), word(data + 2));
  }
}

static void from_wire(void) {
  static unsigned char in[MAX_PAYLOAD + 3];
  static size_t have;
  ssize_t got = read(wire, in + have, sizeof in - have);
  if (got <= 0) return;
  have += (size_t)got;
  size_t at = 0;
  while (have - at >= 3) {
    size_t len = word(in + at + 1);
    if (len > MAX_PAYLOAD) {
      have = 0;
      return;
    }
    if (have - at - 3 < len) break;
    receive(in[at], in + at + 3, len);
    at += 3 + len;
  }
  memmove(in, in + at, have - at);
  have -= at;
}

static void from_program(void) {
  static unsigned char out[MAX_PAYLOAD];
  size_t len = 0;
  while (len < sizeof out) {
    ssize_t got = read(master, out + len, sizeof out - len);
    if (got > 0) {
      len += (size_t)got;
    } else if (got < 0 && errno == EINTR) {
      continue;
    } else {
      break;
    }
  }
  report_state();
  if (len > 0) send_message('o', out, len);
}

static void from_idler(void) {
  uint32_t count;
  while (read(hear_idle, &count, sizeof count) == (ssize_t)sizeof count) {
    if (count == keys) send_message('d', (const unsigned char *)&count, sizeof count);
  }
}

int main(void) {
  wire = open("/dev/hvc0", O_RDWR | O_NOCTTY | O_CLOEXEC);
  if (wire < 0) return 1;
  struct termios raw;
  tcgetattr(wire, &raw);
  cfmakeraw(&raw);
  tcsetattr(wire, TCSANOW, &raw);
  send_message('s', (const unsigned char *)"\1\1ready", 7);
  start_idler();
  int polls = 0;
  for (;;) {
    // `poll` skips a negative descriptor, so no session is no special case.
    struct pollfd fds[3] = {{.fd = wire, .events = POLLIN},
                            {.fd = master, .events = POLLIN},
                            {.fd = hear_idle, .events = POLLIN}};
    // The flags change without output (`read -s`), so they are read for one
    // second after any traffic; an idle terminal costs nothing.
    int ready = poll(fds, 3, polls > 0 ? STATE_POLL_MS : -1);
    if (ready == 0) {
      polls--;
      report_state();
      continue;
    }
    if (ready < 0) continue;
    polls = STATE_POLLS;
    if (fds[0].revents & POLLIN) from_wire();
    if (master >= 0 && (fds[1].revents & POLLIN)) from_program();
    if (fds[2].revents & POLLIN) from_idler();
    if (master >= 0 && (fds[1].revents & POLLHUP) && !(fds[1].revents & POLLIN)) {
      // `exit`: the shell is gone, so a new one starts in the same size.
      struct winsize size = {.ws_row = 24, .ws_col = 80};
      ioctl(master, TIOCGWINSZ, &size);
      start_session(size.ws_col, size.ws_row);
    }
  }
}
