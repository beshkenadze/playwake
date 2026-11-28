//! The PC's sound between the network and the speaker. The host sends one
//! 5 ms Opus packet after another, and after every four of them two parity
//! packets that rebuild up to two lost ones. The speaker asks for the next
//! 5 ms whenever it has room (`Playout::pull`), so its clock sets the pace:
//! a few packets wait here to ride out the network's jitter, a packet that
//! did not come in time is concealed in its own slot, and a buffer that grows
//! or runs dry because the two clocks differ is trimmed or stretched.

/// What the speaker plays for the next 5 ms.
#[derive(Debug, PartialEq)]
pub enum Sound {
    /// Decode and play this Opus packet.
    Play(Vec<u8>),
    /// The packet is missing: let the decoder conceal it (decode no data).
    Conceal,
    /// Nothing to play yet: play 5 ms of silence, without the decoder.
    Silence,
}

/// What the sound went through so far, and how much of it waits now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioStats {
    /// Sound packets that arrived.
    pub packets: u64,
    /// Lost packets rebuilt from parity in time to play.
    pub recovered: u64,
    /// Packets that neither came nor were rebuilt by their turn: concealed.
    pub lost: u64,
    /// Packets that came after their turn, or twice.
    pub late: u64,
    /// Slots concealed because nothing waited: the buffer ran dry.
    pub stretched: u64,
    /// Packets left out to bring the delay back down.
    pub skipped: u64,
    /// Packets waiting now, the next one to play included.
    pub depth: u32,
}

use std::collections::BTreeMap;

/// Packets that wait before the first plays: 20 ms of room for jitter. It
/// also lets the parity of a block, sent after its fourth packet, come in
/// time to rebuild its first.
const TARGET: usize = 4;
/// More waiting than this is cut back to `TARGET` at once: 80 ms in all.
const MOST_WAITING: usize = TARGET + 12;
/// Slots, 1 s, over which the fewest waiting packets are watched. When even
/// the fewest were more than `TARGET`, the surplus never helped and goes.
const WINDOW: u32 = 200;
/// Slots concealed in a row on a dry buffer before it goes silent and fills again.
const DRY_LIMIT: usize = 8;
/// Most packets kept while nothing plays them: 2 s.
const MOST_STORED: usize = 400;
/// A packet this far from the next to play means the host counts anew.
const RESYNC: i64 = 1000;

const RTP_HEADER: usize = 12;
const FEC_HEADER: usize = 12;
const OPUS_DATA: u8 = 97;
const OPUS_PARITY: u8 = 127;
const DATA_SHARDS: usize = 4;
const PARITY_SHARDS: usize = 2;
/// The parity matrix of the host's sound: GameStream's own, not the Cauchy
/// matrix of its video.
const PARITY: [[u8; DATA_SHARDS]; PARITY_SHARDS] = [[0x77, 0x40, 0x38, 0x0e], [0xc7, 0xa7, 0x0d, 0x6c]];

/// Four packets and their two parity packets, as far as they came.
#[derive(Default)]
struct Block {
    data: [Option<Vec<u8>>; DATA_SHARDS],
    parity: [Option<Vec<u8>>; PARITY_SHARDS],
}

impl Block {
    /// Rebuilds the missing packets when enough of the block came, all of
    /// one size as the host's code needs. Returns the indices rebuilt.
    fn recover(&mut self) -> Vec<usize> {
        let missing: Vec<usize> = (0..DATA_SHARDS).filter(|&index| self.data[index].is_none()).collect();
        let shards: Vec<Option<Vec<u8>>> = self.data.iter().chain(&self.parity).cloned().collect();
        let mut sizes = shards.iter().flatten().map(Vec::len);
        let size = sizes.next();
        if missing.is_empty() || shards.iter().flatten().count() < DATA_SHARDS || sizes.any(|other| Some(other) != size) {
            return Vec::new();
        }
        let mut shards = shards;
        if !crate::fec::recover_with(&mut shards, DATA_SHARDS, |row, data| PARITY[row][data]) { return Vec::new(); }
        for &index in &missing { self.data[index] = shards[index].take(); }
        missing
    }
}

pub struct Playout {
    /// The next slot to play, as a sequence number that does not wrap.
    /// `None` until the first packet.
    next: Option<u64>,
    /// The newest packet that came or was rebuilt.
    newest: u64,
    /// By the sequence number of their first packet.
    blocks: BTreeMap<u64, Block>,
    playing: bool,
    /// Whether anything played since the first packet: until then a packet
    /// may come before the one the sound would start on.
    started: bool,
    /// The last packet far from the sound, if it was not followed.
    far: Option<u16>,
    /// Slots concealed in a row on a dry buffer.
    dry: usize,
    fewest: usize,
    watched: u32,
    stats: AudioStats,
}

impl Default for Playout {
    fn default() -> Self { Self::new() }
}

impl Playout {
    pub fn new() -> Self {
        Self { next: None, newest: 0, blocks: BTreeMap::new(), playing: false, started: false, far: None, dry: 0,
            fewest: usize::MAX, watched: 0, stats: AudioStats::default() }
    }

    /// Takes one sound datagram from the host: an Opus packet or a parity packet.
    pub fn push(&mut self, datagram: &[u8]) {
        if datagram.len() <= RTP_HEADER { return; }
        match datagram[1] & 0x7f {
            OPUS_DATA => self.push_data(u16::from_be_bytes([datagram[2], datagram[3]]), &datagram[RTP_HEADER..]),
            OPUS_PARITY if datagram.len() > RTP_HEADER + FEC_HEADER => {
                let header = &datagram[RTP_HEADER..RTP_HEADER + FEC_HEADER];
                let base = u16::from_be_bytes([header[2], header[3]]);
                self.push_parity(header[0] as usize, base, &datagram[RTP_HEADER + FEC_HEADER..]);
            }
            _ => {}
        }
    }

    /// `sequence` as a number that does not wrap, near the next slot.
    fn unwrap(&self, next: u64, sequence: u16) -> u64 {
        next.wrapping_add_signed(sequence.wrapping_sub(next as u16) as i16 as i64)
    }

    fn push_data(&mut self, sequence: u16, payload: &[u8]) {
        self.stats.packets += 1;
        let near = self.next.is_some_and(|next| (self.unwrap(next, sequence) as i64 - next as i64).abs() < RESYNC);
        if !near {
            // A host that counts anew sends one packet after another far from
            // the sound; a single one is a stray packet from long ago.
            if self.next.is_some() && self.far != Some(sequence.wrapping_sub(1)) {
                self.far = Some(sequence);
                self.stats.late += 1;
                return;
            }
            self.anchor(sequence);
        }
        self.far = None;
        let sequence = self.unwrap(self.next.unwrap(), sequence);
        // Before the sound starts, a packet that overtook an earlier one
        // does not make that one late.
        if !self.started { self.next = self.next.map(|next| next.min(sequence)); }
        let late = sequence < self.next.unwrap();
        if late { self.stats.late += 1; }
        // A packet too late to play still helps parity rebuild the rest of
        // its block, while the block has slots to come.
        if late && (sequence & !3) + DATA_SHARDS as u64 <= self.next.unwrap() { return; }
        let block = self.blocks.entry(sequence & !3).or_default();
        let slot = &mut block.data[(sequence & 3) as usize];
        if slot.is_some() {
            if !late { self.stats.late += 1; }
            return;
        }
        *slot = Some(payload.to_vec());
        if !late { self.newest = self.newest.max(sequence); }
        self.recover(sequence & !3);
        if self.depth() > MOST_STORED { self.cut_back(); }
    }

    /// Starts anew on the packet with this sequence number, or the block.
    fn anchor(&mut self, sequence: u16) {
        *self = Self { stats: self.stats, ..Self::new() };
        // Far from zero, so the numbers never go below it.
        let first = (1 << 32) + sequence as u64;
        self.next = Some(first);
        self.newest = first - 1;
    }

    fn push_parity(&mut self, index: usize, base: u16, shard: &[u8]) {
        if self.next.is_none() { self.anchor(base); }
        let next = self.next.unwrap();
        let base = self.unwrap(next, base);
        if index >= PARITY_SHARDS || base % 4 != 0 || base + DATA_SHARDS as u64 <= next || base >= next + RESYNC as u64 {
            return;
        }
        let block = self.blocks.entry(base).or_default();
        if block.parity[index].is_none() {
            block.parity[index] = Some(shard.to_vec());
            self.recover(base);
        }
    }

    fn recover(&mut self, base: u64) {
        let Some(block) = self.blocks.get_mut(&base) else { return };
        for index in block.recover() {
            let sequence = base + index as u64;
            if !self.started { self.next = self.next.map(|next| next.min(sequence)); }
            // A packet rebuilt after its turn is not played.
            if sequence >= self.next.unwrap_or(0) {
                self.stats.recovered += 1;
                self.newest = self.newest.max(sequence);
            }
        }
    }

    /// Packets waiting, from the next slot to the newest packet.
    fn depth(&self) -> usize {
        match self.next {
            Some(next) if self.newest >= next => (self.newest - next + 1) as usize,
            _ => 0,
        }
    }

    /// Leaves out every slot before `sequence`.
    fn skip_to(&mut self, sequence: u64) {
        let Some(next) = self.next else { return };
        if sequence <= next { return; }
        self.stats.skipped += sequence - next;
        self.next = Some(sequence);
        self.blocks.retain(|&base, _| base + DATA_SHARDS as u64 > sequence);
    }

    /// Plays from `TARGET` packets before the newest.
    fn cut_back(&mut self) {
        self.skip_to(self.newest + 1 - TARGET as u64);
    }

    /// The next 5 ms for the speaker.
    pub fn pull(&mut self) -> Sound {
        self.next_sound()
    }

    fn next_sound(&mut self) -> Sound {
        let Some(_) = self.next else { return Sound::Silence };
        if !self.playing {
            if self.depth() < TARGET { return Sound::Silence; }
            self.cut_back();
            (self.playing, self.started, self.dry, self.fewest, self.watched) = (true, true, 0, usize::MAX, 0);
        }
        if self.depth() > MOST_WAITING { self.cut_back(); }
        self.fewest = self.fewest.min(self.depth());
        self.watched += 1;
        if self.watched == WINDOW {
            if self.fewest > TARGET { self.skip_to(self.next.unwrap() + (self.fewest - TARGET) as u64); }
            (self.fewest, self.watched) = (usize::MAX, 0);
        }
        if self.depth() == 0 {
            // Nothing came yet: conceal this slot and still wait for the packet.
            self.dry += 1;
            if self.dry > DRY_LIMIT {
                self.playing = false;
                return Sound::Silence;
            }
            self.stats.stretched += 1;
            return Sound::Conceal;
        }
        self.dry = 0;
        let next = self.next.unwrap();
        // Kept in its block until the block is done: parity that comes later
        // needs it to rebuild the others.
        let packet = self.blocks.get(&(next & !3)).and_then(|block| block.data[(next & 3) as usize].clone());
        self.next = Some(next + 1);
        if (next + 1) % DATA_SHARDS as u64 == 0 { self.blocks.remove(&(next & !3)); }
        match packet {
            Some(packet) => Sound::Play(packet),
            None => {
                self.stats.lost += 1;
                Sound::Conceal
            }
        }
    }

    pub fn stats(&self) -> AudioStats {
        AudioStats { depth: self.depth() as u32, ..self.stats }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A data packet as the host sends it: RTP header, then the Opus packet.
    pub(crate) fn data(sequence: u16, payload: &[u8]) -> Vec<u8> {
        let mut packet = vec![0x80, 97];
        packet.extend(sequence.to_be_bytes());
        packet.extend((sequence as u32 * 5).to_be_bytes());
        packet.extend([0; 4]);
        packet.extend(payload);
        packet
    }

    /// A parity packet: RTP header, the parity header, then the shard.
    fn parity(base: u16, index: u8, shard: &[u8]) -> Vec<u8> {
        let mut packet = vec![0x80, 127];
        packet.extend(base.wrapping_add(4 + index as u16).to_be_bytes());
        packet.extend([0; 8]);
        packet.extend([index, 97]);
        packet.extend(base.to_be_bytes());
        packet.extend((base as u32 * 5).to_be_bytes());
        packet.extend([0; 4]);
        packet.extend(shard);
        packet
    }

    /// One block as the host's library (nanors, with the sound matrix)
    /// encodes it: four data shards, then two parity shards.
    const HOST_BLOCK: [[u8; 8]; 6] = [
        [5, 16, 27, 38, 49, 60, 71, 82],
        [42, 53, 64, 75, 86, 97, 108, 119],
        [79, 90, 101, 112, 123, 134, 145, 156],
        [116, 127, 138, 149, 160, 171, 182, 193],
        [149, 142, 250, 137, 127, 115, 82, 252],
        [171, 0, 4, 59, 123, 62, 9, 219],
    ];

    /// A payload that names its packet.
    fn opus(sequence: u16) -> Vec<u8> { vec![(sequence >> 8) as u8, sequence as u8, 0xfc] }

    fn played(sequence: u16) -> Sound { Sound::Play(opus(sequence)) }

    /// A playout that has started on packets `first..first + TARGET`.
    fn started(first: u16) -> Playout {
        let mut playout = Playout::new();
        for sequence in (0..TARGET as u16).map(|index| first.wrapping_add(index)) {
            playout.push(&data(sequence, &opus(sequence)));
        }
        playout
    }

    fn pulls(playout: &mut Playout, count: usize) -> Vec<Sound> {
        (0..count).map(|_| playout.pull()).collect()
    }

    #[test]
    fn stays_silent_until_the_delay_has_filled_then_plays_in_order() {
        let mut playout = Playout::new();
        assert_eq!(playout.pull(), Sound::Silence);
        for sequence in 0..TARGET as u16 - 1 { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(playout.pull(), Sound::Silence);
        playout.push(&data(TARGET as u16 - 1, &opus(TARGET as u16 - 1)));
        assert_eq!(playout.stats().depth, TARGET as u32);
        assert_eq!(pulls(&mut playout, TARGET), (0..TARGET as u16).map(played).collect::<Vec<_>>());
    }

    #[test]
    fn starts_on_the_newest_packets_when_more_than_the_delay_waited() {
        let mut playout = Playout::new();
        for sequence in 0..10 { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(playout.pull(), played(10 - TARGET as u16));
    }

    #[test]
    fn puts_packets_that_swapped_places_back_in_order() {
        let mut playout = Playout::new();
        for sequence in [1, 0, 3, 2] { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(pulls(&mut playout, 4), (0..4).map(played).collect::<Vec<_>>());
        assert_eq!(playout.stats().lost, 0);
    }

    #[test]
    fn rebuilds_a_lost_packet_from_the_hosts_parity() {
        let mut playout = Playout::new();
        for sequence in [0, 1, 3] { playout.push(&data(sequence, &HOST_BLOCK[sequence as usize])); }
        playout.push(&parity(0, 1, &HOST_BLOCK[5]));
        let sounds = pulls(&mut playout, 4);
        assert_eq!(sounds, (0..4).map(|index| Sound::Play(HOST_BLOCK[index].to_vec())).collect::<Vec<_>>());
        assert_eq!((playout.stats().recovered, playout.stats().lost), (1, 0));
    }

    #[test]
    fn parity_that_comes_after_a_packet_of_its_block_played_still_rebuilds() {
        let mut playout = Playout::new();
        for sequence in [0, 1, 3] { playout.push(&data(sequence, &HOST_BLOCK[sequence as usize])); }
        assert_eq!(playout.pull(), Sound::Play(HOST_BLOCK[0].to_vec()));
        playout.push(&parity(0, 0, &HOST_BLOCK[4]));
        assert_eq!(pulls(&mut playout, 2), [Sound::Play(HOST_BLOCK[1].to_vec()), Sound::Play(HOST_BLOCK[2].to_vec())]);
    }

    #[test]
    fn plays_a_first_packet_that_parity_rebuilt_before_the_sound_started() {
        let mut playout = Playout::new();
        for sequence in [1, 2, 3] { playout.push(&data(sequence, &HOST_BLOCK[sequence as usize])); }
        playout.push(&parity(0, 0, &HOST_BLOCK[4]));
        assert_eq!(pulls(&mut playout, 4), (0..4).map(|index| Sound::Play(HOST_BLOCK[index].to_vec())).collect::<Vec<_>>());
    }

    #[test]
    fn a_packet_too_late_to_play_still_helps_rebuild_the_next_one() {
        let mut playout = Playout::new();
        for sequence in [0, 3] { playout.push(&data(sequence, &HOST_BLOCK[sequence as usize])); }
        playout.push(&parity(0, 0, &HOST_BLOCK[4]));
        assert_eq!(pulls(&mut playout, 2), [Sound::Play(HOST_BLOCK[0].to_vec()), Sound::Conceal]);
        playout.push(&data(1, &HOST_BLOCK[1]));
        assert_eq!(pulls(&mut playout, 2), [Sound::Play(HOST_BLOCK[2].to_vec()), Sound::Play(HOST_BLOCK[3].to_vec())]);
        assert_eq!(playout.stats().late, 1);
    }

    #[test]
    fn an_old_packet_after_the_sound_went_silent_does_not_play_old_sound_again() {
        let mut playout = started(0);
        assert_eq!(pulls(&mut playout, TARGET), (0..4).map(played).collect::<Vec<_>>());
        for sequence in [4, 5, 6] { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(pulls(&mut playout, 3), (4..7).map(played).collect::<Vec<_>>());
        pulls(&mut playout, DRY_LIMIT);
        assert_eq!(playout.pull(), Sound::Silence);
        playout.push(&data(4, &opus(4)));
        playout.push(&data(7, &opus(7)));
        assert_eq!(playout.pull(), Sound::Silence);
        for sequence in 8..7 + TARGET as u16 { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(playout.pull(), played(7));
    }

    #[test]
    fn one_stray_packet_from_long_ago_does_not_flush_the_sound() {
        let mut playout = started(5000);
        assert_eq!(playout.pull(), played(5000));
        playout.push(&data(3000, &opus(3000)));
        assert_eq!(playout.pull(), played(5001));
        assert_eq!(playout.stats().late, 1);
    }

    #[test]
    fn parity_that_comes_before_the_first_packet_still_rebuilds() {
        let mut playout = Playout::new();
        playout.push(&parity(0, 0, &HOST_BLOCK[4]));
        for sequence in [0, 1, 3] { playout.push(&data(sequence, &HOST_BLOCK[sequence as usize])); }
        assert_eq!(pulls(&mut playout, 4), (0..4).map(|index| Sound::Play(HOST_BLOCK[index].to_vec())).collect::<Vec<_>>());
    }

    #[test]
    fn a_late_packet_whose_block_had_nothing_yet_still_helps_rebuild() {
        let mut playout = started(0);
        pulls(&mut playout, TARGET);
        // Packet 4 is late; 5 is lost; 6, 7 and parity come before slot 5.
        let base = 4;
        playout.push(&data(8, &HOST_BLOCK[0]));
        assert_eq!(playout.pull(), Sound::Conceal);
        playout.push(&data(base, &HOST_BLOCK[0]));
        for index in [2, 3] { playout.push(&data(base + index, &HOST_BLOCK[index as usize])); }
        playout.push(&parity(base, 0, &HOST_BLOCK[4]));
        assert_eq!(playout.pull(), Sound::Play(HOST_BLOCK[1].to_vec()));
    }

    #[test]
    fn stray_packets_with_live_ones_between_them_do_not_flush_the_sound() {
        let mut playout = started(5000);
        playout.push(&data(3000, &opus(3000)));
        assert_eq!(playout.pull(), played(5000));
        playout.push(&data(5004, &opus(5004)));
        playout.push(&data(3001, &opus(3001)));
        assert_eq!(playout.pull(), played(5001));
    }

    #[test]
    fn conceals_a_lost_packet_in_its_own_slot_so_the_sound_does_not_shift() {
        let mut playout = Playout::new();
        for sequence in [0, 1, 3] { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(pulls(&mut playout, 4), [played(0), played(1), Sound::Conceal, played(3)]);
        for sequence in [4, 5] { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(pulls(&mut playout, 2), [played(4), played(5)]);
        assert_eq!(playout.stats().lost, 1);
    }

    #[test]
    fn drops_a_packet_that_comes_after_its_turn() {
        let mut playout = Playout::new();
        for sequence in [0, 1, 3] { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(pulls(&mut playout, 3), [played(0), played(1), Sound::Conceal]);
        playout.push(&data(2, &opus(2)));
        playout.push(&data(4, &opus(4)));
        assert_eq!(pulls(&mut playout, 2), [played(3), played(4)]);
        assert_eq!((playout.stats().lost, playout.stats().late), (1, 1));
    }

    #[test]
    fn a_packet_rebuilt_after_its_turn_is_neither_played_nor_counted() {
        let mut playout = Playout::new();
        let shard = |sequence: u16| vec![sequence as u8; 3];
        for sequence in [0, 1, 3] { playout.push(&data(sequence, &shard(sequence))); }
        assert_eq!(pulls(&mut playout, 3), [Sound::Play(shard(0)), Sound::Play(shard(1)), Sound::Conceal]);
        playout.push(&parity(0, 0, &[9; 3]));
        assert_eq!(playout.pull(), Sound::Play(shard(3)));
        assert_eq!((playout.stats().recovered, playout.stats().lost), (0, 1));
    }

    #[test]
    fn a_block_whose_packets_differ_in_size_is_not_rebuilt() {
        let mut playout = Playout::new();
        playout.push(&data(0, &[1; 3]));
        playout.push(&data(1, &[2; 4]));
        playout.push(&data(3, &[4; 3]));
        playout.push(&parity(0, 0, &[7; 3]));
        assert_eq!(pulls(&mut playout, 4), [Sound::Play(vec![1; 3]), Sound::Play(vec![2; 4]), Sound::Conceal,
            Sound::Play(vec![4; 3])]);
        assert_eq!(playout.stats().recovered, 0);
    }

    #[test]
    fn a_dry_buffer_is_stretched_without_losing_the_packet_that_comes_late() {
        let mut playout = started(0);
        pulls(&mut playout, TARGET);
        assert_eq!(playout.pull(), Sound::Conceal);
        playout.push(&data(4, &opus(4)));
        assert_eq!(playout.pull(), played(4));
        assert_eq!((playout.stats().stretched, playout.stats().lost), (1, 0));
    }

    #[test]
    fn a_buffer_dry_for_long_goes_silent_and_fills_again_before_playing() {
        let mut playout = started(0);
        pulls(&mut playout, TARGET);
        assert_eq!(pulls(&mut playout, DRY_LIMIT), (0..DRY_LIMIT).map(|_| Sound::Conceal).collect::<Vec<_>>());
        assert_eq!(playout.pull(), Sound::Silence);
        for sequence in 4..4 + TARGET as u16 - 1 { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(playout.pull(), Sound::Silence);
        playout.push(&data(4 + TARGET as u16 - 1, &opus(4 + TARGET as u16 - 1)));
        assert_eq!(playout.pull(), played(4));
    }

    /// Plays `pulls` slots while the host's packets arrive as `arrivals`
    /// says: how many come before each slot. Returns the sounds.
    fn run(playout: &mut Playout, next: &mut u16, pulls: usize, arrivals: impl Fn(usize) -> usize) -> Vec<Sound> {
        (0..pulls).map(|slot| {
            for _ in 0..arrivals(slot) {
                playout.push(&data(*next, &opus(*next)));
                *next = next.wrapping_add(1);
            }
            playout.pull()
        }).collect()
    }

    #[test]
    fn rides_out_packets_that_arrive_in_bunches() {
        let mut playout = started(0);
        let mut next = TARGET as u16;
        // 20 ms of packets at once, every 20 ms.
        let sounds = run(&mut playout, &mut next, 400, |slot| if slot % 4 == 3 { 4 } else { 0 });
        assert!(sounds.iter().all(|sound| matches!(sound, Sound::Play(_))), "{sounds:?}");
        assert_eq!(playout.stats().skipped, 0);
    }

    #[test]
    fn after_a_stall_the_delay_comes_back_down_at_once() {
        let mut playout = started(0);
        let mut next = TARGET as u16;
        run(&mut playout, &mut next, 100, |_| 1);
        // 350 ms with nothing, then everything the host sent meanwhile.
        let stalled = run(&mut playout, &mut next, 70, |_| 0);
        // What waited plays out; then nothing does.
        assert!(!stalled[TARGET + 1..].iter().any(|sound| matches!(sound, Sound::Play(_))), "{stalled:?}");
        assert_eq!(stalled.last(), Some(&Sound::Silence));
        let skipped = playout.stats().skipped;
        for _ in 0..70 { playout.push(&data(next, &opus(next))); next += 1; }
        // Only the newest packets play: as late as before the stall.
        assert_eq!(playout.pull(), played(next - TARGET as u16));
        assert_eq!(playout.stats().depth, TARGET as u32 - 1);
        assert_eq!(playout.stats().skipped - skipped, 70 - TARGET as u64);
    }

    #[test]
    fn a_flood_while_playing_is_cut_back_to_the_delay() {
        let mut playout = started(0);
        playout.pull();
        for sequence in TARGET as u16..TARGET as u16 + 30 { playout.push(&data(sequence, &opus(sequence))); }
        assert_eq!(playout.pull(), played(TARGET as u16 + 30 - TARGET as u16));
    }

    #[test]
    fn keeps_only_the_newest_two_seconds_while_nothing_plays() {
        let mut playout = Playout::new();
        for sequence in 0..1000 { playout.push(&data(sequence, &opus(sequence))); }
        assert!(playout.stats().depth as usize <= MOST_STORED, "{:?}", playout.stats());
        assert!(playout.blocks.len() <= MOST_STORED / DATA_SHARDS + 1);
        assert_eq!(playout.pull(), played(1000 - TARGET as u16));
    }

    #[test]
    fn a_host_clock_that_runs_fast_does_not_build_up_delay() {
        let mut playout = started(0);
        let mut next = TARGET as u16;
        // One packet more every 200 slots: 5000 ppm, so it shows in 10 s.
        let sounds = run(&mut playout, &mut next, 2000, |slot| if slot % 200 == 100 { 2 } else { 1 });
        assert!(playout.stats().depth <= TARGET as u32 + 1, "{:?}", playout.stats());
        assert!(playout.stats().skipped >= 8, "{:?}", playout.stats());
        assert!(sounds.iter().all(|sound| matches!(sound, Sound::Play(_))));
    }

    #[test]
    fn a_host_clock_that_runs_slow_is_stretched_without_losing_sound() {
        let mut playout = started(0);
        let mut next = TARGET as u16;
        let sounds = run(&mut playout, &mut next, 2000, |slot| if slot % 200 == 100 { 0 } else { 1 });
        // Every packet plays, one after another.
        let played: Vec<u16> = sounds.iter().filter_map(|sound| match sound {
            Sound::Play(packet) => Some(u16::from_be_bytes([packet[0], packet[1]])),
            _ => None,
        }).collect();
        assert_eq!(played, (played[0]..played[0] + played.len() as u16).collect::<Vec<_>>());
        assert_eq!(playout.stats().lost, 0);
        // Ten packets short: what waited covers the first few, then each is
        // one concealed slot.
        assert!((5..=10).contains(&playout.stats().stretched), "{:?}", playout.stats());
    }

    #[test]
    fn follows_the_sequence_number_through_its_wrap() {
        let mut playout = started(65534);
        assert_eq!(pulls(&mut playout, 4), [played(65534), played(65535), played(0), played(1)]);
        playout.push(&data(2, &opus(2)));
        assert_eq!(playout.pull(), played(2));
    }

    #[test]
    fn a_host_that_starts_counting_again_is_followed() {
        let mut playout = started(30000);
        pulls(&mut playout, TARGET);
        // The first packet from the new count could be a stray one; the
        // second that follows it shows the host counts anew.
        for sequence in 7..8 + TARGET as u16 { playout.push(&data(sequence, &opus(sequence))); }
        let sounds = pulls(&mut playout, 1 + TARGET);
        assert!(sounds.contains(&played(8)), "{sounds:?}");
    }
}
