/* What the engine does only now and then, at a button or a new part of the song: from the
   ordinary memory, to leave the fast one to what runs for every sound. These lines come first,
   so they take the functions before the wildcard below does. */
  .seldom : {
    *(.text.*13shokado_proto6engine*6Engine4play*)
    *(.text.*13shokado_proto6engine*6Engine4stop*)
    *(.text.*13shokado_proto6engine*6Engine3cut*)
    *(.text.*13shokado_proto6engine*6Engine9cut_track*)
    *(.text.*13shokado_proto6engine*6Engine7silence*)
    *(.text.*13shokado_proto6engine*6Engine11queue_scene*)
    *(.text.*13shokado_proto6engine*6Engine10start_part*)
    *(.text.*13shokado_proto6engine*6Engine6coming*)
    *(.text.*13shokado_proto6engine*6Engine4need*)
    /* Once for each piece of sound, not for each moment of it: the modulation matrix. */
    *(.text.*13shokado_proto6engine*6Engine5moved*)
    *(.text.*13shokado_proto6engine*6Engine6shared*)
    *(.text.*13shokado_proto6engine*6Engine6values*)
    *(.text.*13shokado_proto6engine*6Engine8sends_of*)
    *(.text.*13shokado_proto6engine*6Engine9strike_of*)
    *(.text.*13shokado_proto6engine*6Engine8fill_now*)
    *(.text.*13shokado_proto6engine*6Engine8run_fill*)
    /* Starting a note and letting one go for want of time: once a note, not for each moment
       of it. */
    *(.text.*13shokado_proto6engine*6Engine5start*)
    *(.text.*13shokado_proto6engine*6Engine11fade_oldest*)
    /* The screens ask for these on the second core, where they aren't built into them. */
    *(.text.*13shokado_proto6engine*6Engine8position*)
    *(.text.*13shokado_proto6engine*10SampleInfo6values*)
    *(.text.*13shokado_proto6engineNtB5_6Engine11since_start*)
    /* The resonator, which the fast memory has no room for. */
    *(.text.*13shokado_proto5rings*)
    /* Only when a card or a file of it is opened, not while it is read. */
    *(.text.*13shokado_proto5exfatNt*6Volume5mount*)
    *(.text.*13shokado_proto5exfatNt*6Volume4find*)
    *(.text.*13shokado_proto5exfatNt*4Name3set*)
  } > CODE

/* Code that runs from the fast memory next to the processor (ITCM): a build loaded over USB
   only, so that there is more room for one, and the sound is quicker (#78). load.rs copies
   it there. The second core can't reach it, tools/image.py checks that it doesn't try. */
  .itcm ORIGIN(ITCM) : {
    __itcm_start = .;
    . += 8; /* nothing lives at address 0 */
    /* The sound. */
    *(.text.*13shokado_proto6engine*)
    *(.text.*13shokado_proto7effects*5State*)
    *(.text.*13shokado_proto5sends*)
    *(.text.*13shokado_proto6reverb*)
    *(.text.*13shokado_proto8granular*Clouds*)
    *(.text.*13shokado_proto9wavetable*Oscillators*)
    *(.text.*10fast_stack3run4call*run_sound*)
    /* The card and reading its files: only the first core does that. Writing them isn't
       needed quickly, and there is no room for it (#67). */
    *(.text.*13shokado_proto5exfatNt*)
    *(.text.*13shokado_proto5exfat4Disk*)
    . = ALIGN(8); /* the memory checks itself in eights */
    __itcm_end = .;
  } > ITCM
  /DISCARD/ : { *(.sleeper) }
