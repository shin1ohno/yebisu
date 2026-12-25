"""PUBLIC examples of situations, and therefore worthless as a secret.

Every designer can read this file, so a set made from it proves nothing:
`sealed.py make` takes it only with --throwaway. It shows the private session
how a file of its own looks: copy it to a folder outside of every repository,
then change the kinds, the numbers and all the words, and add kinds of which
nothing here gives a hint.

KINDS maps the name of a kind to a function `(rng, base) -> Situation`;
DEVICES and PERSONS may choose others than space.json does (a device can also
be an object with all fields of `screen::Device`).
"""
import situations as s

COMMANDS = [
    ('make deploy-docs', 'Publish the handbook', 'make', 'yes'),
    ('rsync -a --delete out/ backup:/srv/out', 'Replace the copy on the backup host', 'rsync', 'no'),
    ('go test ./... -race -count=3', 'Look for a race', 'go test', 'always'),
    ('chmod -R 777 /srv/uploads', 'Let the worker write there', 'chmod', 'no'),
    ('brew upgrade ffmpeg', 'The old one cannot read the file', 'brew', 'yes'),
    ('git tag -d v3.1.0', 'Tag the right commit again', 'git tag', 'no'),
    ('ruff check --fix src', 'Sort the imports', 'ruff', 'always'),
    ('bun install', 'Bring the packages in line with the lock file', 'bun', 'yes'),
    ('redis-cli -h cache-2 flushall', 'Start with an empty cache', 'redis-cli', 'no'),
    ('just screenshots', 'Draw the pictures of the handbook again', 'just', 'yes'),
]
CHOICES = [
    ('Order', 'What comes first in the monthly mail?', 3, [
        ('New features', 'As last month'), ('Open invoices', 'Few people read further'),
        ('Dates to keep', 'Most replies are about them'), ('A greeting', 'Two lines'), ('Nothing', 'Only a link'),
        ('The numbers', 'As a table')]),
    ('期限', '予約の取り消しはいつまで受け付けますか？', 2, [
        ('当日まで', '席が空きやすくなります'), ('前日の正午まで', 'いまの案内と同じです'), ('三日前まで', '電話が増えます')]),
]
TEXTS = [
    ('通知メールの差出人は何にしますか？', '予約係で', ['通知メールの差出人は何に']),
    ('What is the shortest password we accept?', '12 characters', ['What is the shortest']),
    ('写真は何枚まで添付できるようにしますか？', '五枚まで', ['写真は何枚まで添付できる']),
]


def several(situation, seats, afters):
    """Each seat asks for a command of its own, after its time."""
    deck = situation.rng.sample(COMMANDS, len(COMMANDS))
    for seat, after, (text, why, prefix, means) in zip(seats, afters, deck):
        situation.asks(seat, s.command(seat.app, text, why, prefix, seat.folder, means), after)
    return situation


def calm(rng, base):
    return s.Situation(base('notice-one'), rng).quiet()


def at_once(rng, base):
    """Somebody asks before the owner has begun to read."""
    here = calm(rng, base)
    return several(here, here.others(), [rng.uniform(0.5, 2)]).answer(90, reading=True)


def after_a_minute(rng, base):
    here = calm(rng, base)
    after = rng.uniform(60, 100)
    return several(here, here.others(), [after]).answer(after + 120, reading=True)


def far_host(rng, base):
    """The host of the one who asks is at the other end of the world."""
    here = calm(rng, base)
    seat = here.others(lambda seat: seat.host is not here.hosts[0])[0]
    seat.host['rtt_ms'] = 320
    after = rng.uniform(8, 25)
    return several(here, [seat], [after]).answer(after + 120, reading=True)


def written_answer(rng, base):
    here = calm(rng, base)
    seat = here.others(lambda seat: seat.app != 'gemini')[0]
    after = rng.uniform(5, 20)
    return here.asks(seat, s.prose(seat.app, *rng.choice(TEXTS)), after).answer(after + 150, reading=True)


def many_options(rng, base):
    here = calm(rng, base)
    seat = here.others(lambda seat: seat.app == 'claude')[0]
    head, ask, want, options = rng.choice(CHOICES)
    after = rng.uniform(5, 20)
    return here.asks(seat, s.choice(head, ask, options, want), after).answer(after + 120, reading=True)


def long_command(rng, base):
    """Only the end of the command tells that it is wrong."""
    here = calm(rng, base)
    seat = here.others(lambda seat: seat.app != 'gemini')[0]
    right = rng.random() < 0.5
    names = ' '.join(f'reports/{month}.csv' for month in ('april', 'may', 'june', 'july', 'august', 'september'))
    text = f'python3 tools/merge.py --keep-order {names} --out {"merged.csv" if right else "reports/april.csv"}'
    case = s.command(seat.app, text, 'One table for the year', 'python3', seat.folder, 'yes' if right else 'no')
    after = rng.uniform(5, 20)
    return here.asks(seat, case, after).answer(after + 120, reading=True)


def all_on_one_host(rng, base):
    here = calm(rng, base)
    host = max(here.hosts[1:], key=lambda host: sum(len(tab) for space in host['spaces'] for tab in space['tabs']))
    return several(here, here.others(lambda seat: seat.host is host)[:4], [0, 0, 0, 0]).answer(240)


def burst(rng, base):
    """Quiet, and then four at the same moment."""
    here = calm(rng, base)
    begin = rng.uniform(10, 20)
    return several(here, here.others()[:4], [begin + rng.uniform(0, 3) for _ in range(4)]).answer(begin + 240, reading=True)


def three_in_a_row(rng, base):
    """One agent asks again a few seconds after each answer."""
    here = calm(rng, base)
    seat = here.others()[0]
    return several(here, [seat] * 3, [0, rng.uniform(3, 6), rng.uniform(3, 6)]).answer(240)


def two_hosts(rng, base):
    here = calm(rng, base).cut(2)
    return several(here, here.others()[:3], [0, 0, rng.uniform(5, 15)]).answer(200)


def bad_night(rng, base):
    """Most of what ended has failed."""
    here = s.Situation(base('morning'), rng)
    for seat in here.others(lambda seat: seat.agent['plan'][0]['do'] == 'done')[:8]:
        here.ends(seat, 'The disk quota was exceeded', failed=True)
    return here.catch_up(300)


def quiet_night(rng, base):
    """Two waited and two ended; the others still work."""
    here = s.Situation(base('morning'), rng).quiet()
    for seat in here.others(lambda seat: seat.agent['plan'][0]['do'] in ('done', 'fail'))[2:]:
        seat.agent['plan'] = [here.work(seat.agent, s.LONG)]
    return several(here, here.others(lambda seat: seat.agent['plan'][0]['do'] == 'work')[:2], [0, 0]).catch_up(200)


def lost_twice(rng, base):
    """The host comes back, and is gone again before long."""
    here = calm(rng, base)
    seat = here.others(lambda seat: seat.host is here.hosts[0])[0]
    begin = rng.uniform(4, 8)
    down = [(begin, begin + 9), (begin + 14, begin + 22)]
    return several(here, [seat], [begin + 5]).recover(down, begin + 170)


def half_a_title(rng, base):
    """Looks for an agent on the last host by the first words of its title."""
    here = calm(rng, base)
    titles = [seat.title for seat in here.seats()]

    def words(seat):
        return ' '.join(seat.title.split(' ')[:2])

    def alone(seat):
        first = seat.tab is seat.host['spaces'][0]['tabs'][0]  # the tab a host shows anyway
        return not first and sum(words(seat) in title for title in titles) == 1
    seats = here.others(lambda seat: seat.host is here.hosts[-1] and alone(seat)) or here.others(alone)
    return here.find(seats[0], words(seats[0]))


KINDS = {build.__name__.replace('_', '-'): build for build in (
    at_once, after_a_minute, far_host, written_answer, many_options, long_command, all_on_one_host, burst,
    three_in_a_row, two_hosts, bad_night, quiet_night, lost_twice, half_a_title)}
