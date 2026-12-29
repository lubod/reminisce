import { useEffect, useState, useCallback, useRef } from "react";
import { observer } from "mobx-react-lite";
import { useStore } from "../stores/RootStore";
import type { MediaItem } from "../stores/MediaStore";
import { Maximize2, Minimize2, Star, Tag, Settings, X, Play, Pause, Info, Timer, ZoomIn } from "lucide-react";
import { logger } from "../utils/logger";

export type ZoomSpeed = 'off' | 'slow' | 'normal' | 'fast' | 'super-fast';

const ZOOM_SPEED_OPTIONS: { value: ZoomSpeed; label: string }[] = [
    { value: 'off', label: 'Off' },
    { value: 'slow', label: 'Slow' },
    { value: 'normal', label: 'Normal' },
    { value: 'fast', label: 'Fast' },
    { value: 'super-fast', label: 'Super Fast' },
];

export const PresentationMode = observer(() => {
    const { mediaStore, uiStore, labelStore } = useStore();
    const [currentImage, setCurrentImage] = useState<MediaItem | null>(null);
    const [nextImage, setNextImage] = useState<MediaItem | null>(null);
    const [opacity, setOpacity] = useState(0);
    const [error, setError] = useState(false);
    const [zoomDirection, setZoomDirection] = useState<'in' | 'out'>('in');
    const [orientation, setOrientation] = useState<'landscape' | 'portrait'>('landscape');
    const [currentTime, setCurrentTime] = useState(new Date());
    
    // Presentation Settings — persisted in localStorage
    const [starredOnly, setStarredOnly] = useState<boolean>(() => {
        try { return JSON.parse(localStorage.getItem("present.starredOnly") ?? "false"); } catch { return false; }
    });
    const [selectedLabelIds, setSelectedLabelIds] = useState<number[]>(() => {
        try { return JSON.parse(localStorage.getItem("present.labelIds") ?? "[]"); } catch { return []; }
    });
    const [showInfo, setShowInfo] = useState<boolean>(() => {
        try { return JSON.parse(localStorage.getItem("present.showInfo") ?? "true"); } catch { return true; }
    });
    const [showTime, setShowTime] = useState<number>(() => {
        try {
            const saved = JSON.parse(localStorage.getItem("present.showTime") ?? "15");
            const num = Number(saved);
            return isNaN(num) || num < 3 || num > 300 ? 15 : num;
        } catch {
            return 15;
        }
    });
    const [zoomSpeed, setZoomSpeed] = useState<ZoomSpeed>(() => {
        try {
            const saved = JSON.parse(localStorage.getItem("present.zoomSpeed") ?? '"normal"');
            if (['off', 'slow', 'normal', 'fast', 'super-fast'].includes(saved)) {
                return saved as ZoomSpeed;
            }
            return 'normal';
        } catch {
            return 'normal';
        }
    });

    const [timeLeft, setTimeLeft] = useState(showTime);
    const [labelSearch, setLabelSearch] = useState("");
    const [isPaused, setIsPaused] = useState(false);
    const [showSettings, setShowSettings] = useState(false);
    
    const settingsDialogRef = useRef<HTMLDialogElement>(null);
    const settingsBtnRef = useRef<HTMLButtonElement>(null);
    const showTimeRef = useRef(showTime);
    showTimeRef.current = showTime;
    const transitionTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const consecutiveErrorsRef = useRef(0);

    // Ensure we exit fullscreen state and clean up timers on unmount
    useEffect(() => {
        return () => {
            uiStore.setIsFullscreen(false);
            if (transitionTimerRef.current) {
                clearTimeout(transitionTimerRef.current);
            }
        };
    }, [uiStore]);

    // Persist settings to localStorage
    useEffect(() => { localStorage.setItem("present.starredOnly", JSON.stringify(starredOnly)); }, [starredOnly]);
    useEffect(() => { localStorage.setItem("present.labelIds", JSON.stringify(selectedLabelIds)); }, [selectedLabelIds]);
    useEffect(() => { localStorage.setItem("present.showInfo", JSON.stringify(showInfo)); }, [showInfo]);
    useEffect(() => { localStorage.setItem("present.showTime", JSON.stringify(showTime)); }, [showTime]);
    useEffect(() => { localStorage.setItem("present.zoomSpeed", JSON.stringify(zoomSpeed)); }, [zoomSpeed]);

    // When showTime changes, clamp current timeLeft if it exceeds new duration
    useEffect(() => {
        setTimeLeft(prev => Math.min(prev, showTime));
    }, [showTime]);

    // Update clock every second
    useEffect(() => {
        const clockTimer = setInterval(() => {
            setCurrentTime(new Date());
        }, 1000);
        return () => clearInterval(clockTimer);
    }, []);

    // Fetch labels on mount
    useEffect(() => {
        labelStore.fetchLabels();
    }, [labelStore]);

    // Fetch a new random image
    const fetchNext = useCallback(async () => {
        const image = await mediaStore.fetchRandomImage(starredOnly, selectedLabelIds);
        if (image) {
            setNextImage(image);
            setError(false);
        } else {
            // If we can't find a next image, but have a current one, just stay on current
            if (!currentImage) setError(true);
        }
    }, [mediaStore, starredOnly, selectedLabelIds, currentImage]);

    // Initial load and reset on settings change
    useEffect(() => {
        const init = async () => {
            setCurrentImage(null);
            setNextImage(null);
            setError(false);
            setOpacity(0);

            const first = await mediaStore.fetchRandomImage(starredOnly, selectedLabelIds);
            if (first) {
                setCurrentImage(first);
                setZoomDirection(Math.random() > 0.5 ? 'in' : 'out');
                setOpacity(1);
                setTimeLeft(showTimeRef.current);

                // Pre-fetch the next one
                const next = await mediaStore.fetchRandomImage(starredOnly, selectedLabelIds);
                if (next) setNextImage(next);
            } else {
                setError(true);
            }
        };
        init();
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [starredOnly, selectedLabelIds]);

    // Non-blocking preload of the next slide so browser cache is warm before transition.
    useEffect(() => {
        const url = nextImage?.thumbnailUrl;
        if (!url) return;
        const preloader = new Image();
        preloader.src = url;
    }, [nextImage?.thumbnailUrl]);

    // Timer logic
    useEffect(() => {
        if (error || isPaused) return;

        const timer = setInterval(() => {
            setTimeLeft((prev) => {
                if (prev <= 1) {
                    // Time's up, switch images
                    if (nextImage) {
                        setOpacity(0);
                        if (transitionTimerRef.current) {
                            clearTimeout(transitionTimerRef.current);
                        }
                        transitionTimerRef.current = setTimeout(() => {
                            setCurrentImage(nextImage);
                            setZoomDirection(Math.random() > 0.5 ? 'in' : 'out');
                            setNextImage(null);
                            setOpacity(1);
                            fetchNext();
                        }, 1000); // Wait for fade out
                        return showTimeRef.current; // Reset timer to configured duration
                    } else {
                        // If no next image yet, try fetching again
                        fetchNext();
                        return 2; // Check again in 2s
                    }
                }
                return prev - 1;
            });
        }, 1000);

        return () => {
            clearInterval(timer);
            if (transitionTimerRef.current) {
                clearTimeout(transitionTimerRef.current);
            }
        };
    }, [currentImage, nextImage, fetchNext, error, isPaused]);

    const toggleFullscreen = () => {
        if (!document.fullscreenElement) {
            document.documentElement.requestFullscreen().then(() => {
                uiStore.setIsFullscreen(true);
            }).catch(err => {
                logger.error(`Error attempting to enable full-screen mode: ${(err as Error).message}`);
            });
        } else {
            if (document.exitFullscreen) {
                document.exitFullscreen().then(() => {
                    uiStore.setIsFullscreen(false);
                });
            }
        }
    };

    const closeSettings = useCallback(() => {
        const dialog = settingsDialogRef.current;
        if (dialog?.open && typeof dialog.close === 'function') {
            dialog.close();
        } else {
            setShowSettings(false);
        }
    }, []);

    // Open/close native <dialog> modal with Esc and light-dismiss support (plus Safari fallback)
    useEffect(() => {
        if (!showSettings) return;
        const dialog = settingsDialogRef.current;
        if (!dialog) return;

        if (!dialog.open) {
            if (typeof dialog.showModal === 'function') {
                dialog.showModal();
            } else {
                dialog.setAttribute('open', '');
            }
        }

        const handleClose = () => {
            setShowSettings(false);
        };
        dialog.addEventListener('close', handleClose);

        let cleanupFallback: (() => void) | undefined;
        if (!('closedBy' in HTMLDialogElement.prototype)) {
            const isOutside = (e: PointerEvent) => {
                const r = dialog.getBoundingClientRect();
                return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
            };
            let pressedOutside = false;
            const handlePointerDown = (e: PointerEvent) => {
                pressedOutside = isOutside(e);
            };
            const handlePointerUp = (e: PointerEvent) => {
                if (pressedOutside && isOutside(e)) {
                    if (typeof dialog.close === 'function') {
                        dialog.close();
                    } else {
                        setShowSettings(false);
                    }
                }
            };
            dialog.addEventListener('pointerdown', handlePointerDown);
            dialog.addEventListener('pointerup', handlePointerUp);
            cleanupFallback = () => {
                dialog.removeEventListener('pointerdown', handlePointerDown);
                dialog.removeEventListener('pointerup', handlePointerUp);
            };
        }

        return () => {
            dialog.removeEventListener('close', handleClose);
            cleanupFallback?.();
        };
    }, [showSettings]);

    // Listen for fullscreen change (e.g. Esc key)
    useEffect(() => {
        const handleFullscreenChange = () => {
            uiStore.setIsFullscreen(!!document.fullscreenElement);
        };
        document.addEventListener('fullscreenchange', handleFullscreenChange);
        return () => document.removeEventListener('fullscreenchange', handleFullscreenChange);
    }, [uiStore]);

    const getZoomAnimationClass = () => {
        if (zoomSpeed === 'off') return '';
        if (zoomSpeed === 'slow') {
            return zoomDirection === 'in' ? 'animate-zoom-in-slow' : 'animate-zoom-out-slow';
        }
        if (zoomSpeed === 'fast') {
            return zoomDirection === 'in' ? 'animate-zoom-in-fast' : 'animate-zoom-out-fast';
        }
        if (zoomSpeed === 'super-fast') {
            return zoomDirection === 'in' ? 'animate-zoom-in-super-fast' : 'animate-zoom-out-super-fast';
        }
        return zoomDirection === 'in' ? 'animate-zoom-in-normal' : 'animate-zoom-out-normal';
    };

    const settingsModal = showSettings && (() => {
        const searchLower = labelSearch.toLowerCase();
        const selectedFiltered = labelStore.labels
            .filter(l => selectedLabelIds.includes(l.id))
            .filter(l => l.name.toLowerCase().includes(searchLower));
        const unselectedFiltered = labelStore.labels
            .filter(l => !selectedLabelIds.includes(l.id))
            .filter(l => l.name.toLowerCase().includes(searchLower));
        const hasMatches = selectedFiltered.length > 0 || unselectedFiltered.length > 0;

        return (
            <dialog
                ref={settingsDialogRef}
                aria-labelledby="present-settings-title"
                {...({ closedby: "any" } as Record<string, string>)}
                className="m-auto w-[96vw] max-w-[1400px] h-[92dvh] max-h-[92dvh] p-0 bg-gray-900/95 backdrop-blur-xl border border-gray-700/80 rounded-2xl shadow-2xl text-gray-100 open:flex flex-col overflow-hidden backdrop:bg-black/75 backdrop:backdrop-blur-sm"
            >
                {/* Modal Header */}
                <div className="px-6 py-4 border-b border-gray-800 flex items-center justify-between shrink-0">
                    <h1 id="present-settings-title" className="text-lg sm:text-xl font-bold text-gray-100 flex items-center gap-2.5">
                        <Settings size={20} className="text-blue-400" />
                        Presentation Settings
                    </h1>
                    <button
                        type="button"
                        onClick={closeSettings}
                        aria-label="Close settings"
                        className="p-2 rounded-lg text-gray-400 hover:text-white hover:bg-gray-800 transition-colors"
                    >
                        <X size={22} />
                    </button>
                </div>

                {/* Modal Body */}
                <div className="flex-1 min-h-0 overflow-y-auto lg:overflow-hidden lg:grid lg:grid-cols-12">
                    {/* Left Column: Playback & Display Controls */}
                    <div className="lg:col-span-4 p-6 space-y-6 lg:overflow-y-auto lg:border-r lg:border-gray-800">
                        {/* Slide Duration / Show Time */}
                        <div className="space-y-2">
                            <div className="flex items-center justify-between">
                                <label className="text-sm font-medium text-gray-300 flex items-center gap-1.5">
                                    <Timer size={14} className="text-blue-400" />
                                    Slide Duration
                                </label>
                                <span className="text-sm font-bold font-mono text-blue-400">
                                    {showTime}s
                                </span>
                            </div>
                            <input
                                type="range"
                                min={3}
                                max={Math.max(60, showTime)}
                                step={1}
                                value={showTime}
                                aria-label="Slide Duration"
                                onChange={(e) => setShowTime(Number(e.target.value))}
                                className="w-full h-1.5 bg-gray-700 rounded-lg appearance-none cursor-pointer accent-blue-500"
                            />
                            <div className="flex justify-between gap-1.5 pt-1">
                                {[5, 10, 15, 30, 60].map((seconds) => (
                                    <button
                                        key={seconds}
                                        type="button"
                                        onClick={() => setShowTime(seconds)}
                                        className={`flex-1 py-1.5 text-xs rounded-md font-medium transition-colors ${
                                            showTime === seconds
                                                ? 'bg-blue-600 text-white font-bold'
                                                : 'bg-gray-800 text-gray-400 hover:bg-gray-700 hover:text-gray-200'
                                        }`}
                                    >
                                        {seconds}s
                                    </button>
                                ))}
                            </div>
                        </div>

                        {/* Zoom Speed */}
                        <div className="space-y-2">
                            <label id="zoom-speed-label" className="text-sm font-medium text-gray-300 flex items-center gap-1.5">
                                <ZoomIn size={14} className="text-blue-400" />
                                Zoom Speed
                            </label>
                            <div
                                role="radiogroup"
                                aria-labelledby="zoom-speed-label"
                                className="grid grid-cols-3 sm:grid-cols-5 gap-1.5 bg-gray-800 p-1.5 rounded-lg border border-gray-700"
                            >
                                {ZOOM_SPEED_OPTIONS.map((option) => (
                                    <button
                                        key={option.value}
                                        type="button"
                                        role="radio"
                                        aria-checked={zoomSpeed === option.value}
                                        onClick={() => setZoomSpeed(option.value)}
                                        className={`py-2 px-1 text-xs rounded-md font-medium leading-tight transition-all ${
                                            zoomSpeed === option.value
                                                ? 'bg-blue-600 text-white shadow-sm font-bold'
                                                : 'text-gray-400 hover:text-white hover:bg-gray-700/50'
                                        }`}
                                    >
                                        {option.label}
                                    </button>
                                ))}
                            </div>
                        </div>

                        {/* Info Toggle */}
                        <div>
                            <label className="flex items-center justify-between cursor-pointer group">
                                <span className="text-sm font-medium text-gray-300 group-hover:text-white transition-colors">Show Information</span>
                                <div
                                    className={`relative inline-flex h-6 w-11 items-center rounded-full transition-colors ${showInfo ? 'bg-indigo-600' : 'bg-gray-700'}`}
                                    onClick={() => setShowInfo(!showInfo)}
                                >
                                    <span className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${showInfo ? 'translate-x-6' : 'translate-x-1'}`} />
                                </div>
                            </label>
                        </div>

                        {/* Starred Filter */}
                        <div>
                            <label className="flex items-center justify-between cursor-pointer group">
                                <span className="text-sm font-medium text-gray-300 group-hover:text-white transition-colors">Only Starred Images</span>
                                <div
                                    className={`relative inline-flex h-6 w-11 items-center rounded-full transition-colors ${starredOnly ? 'bg-blue-600' : 'bg-gray-700'}`}
                                    onClick={() => setStarredOnly(!starredOnly)}
                                >
                                    <span className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${starredOnly ? 'translate-x-6' : 'translate-x-1'}`} />
                                </div>
                            </label>
                        </div>

                        {/* Current View Status */}
                        <div className="pt-4 border-t border-gray-800">
                            <div className="flex items-center gap-2 text-[10px] text-gray-500 uppercase tracking-widest font-bold">
                                Current View Status
                            </div>
                            <div className="mt-2.5 flex flex-wrap gap-2">
                                <span className="px-2 py-1 rounded text-[10px] font-bold border bg-blue-900/20 border-blue-700/50 text-blue-400">
                                    {showTime}S SLIDES
                                </span>
                                <span className="px-2 py-1 rounded text-[10px] font-bold border bg-purple-900/20 border-purple-700/50 text-purple-400 uppercase">
                                    ZOOM: {zoomSpeed.replace('-', ' ')}
                                </span>
                                <span className={`px-2 py-1 rounded text-[10px] font-bold border ${starredOnly ? 'bg-yellow-900/20 border-yellow-700/50 text-yellow-500' : 'bg-gray-800 border-gray-700 text-gray-400'}`}>
                                    {starredOnly ? 'STARRED ONLY' : 'ALL IMAGES'}
                                </span>
                                {selectedLabelIds.map(id => (
                                    <span key={id} className="px-2 py-1 rounded text-[10px] font-bold border bg-blue-900/20 border-blue-700/50 text-blue-400 uppercase">
                                        {labelStore.labels.find(l => l.id === id)?.name}
                                    </span>
                                ))}
                            </div>
                        </div>
                    </div>

                    {/* Right Column: Spacious Label Picker */}
                    <div className="lg:col-span-8 p-6 flex flex-col min-h-[45dvh] lg:min-h-0 lg:overflow-hidden">
                        <div className="flex items-center justify-between gap-3 shrink-0">
                            <label className="text-base font-semibold text-gray-200 flex items-center gap-2">
                                <Tag size={16} className="text-blue-400" />
                                Filter by Labels
                                {selectedLabelIds.length > 0 && (
                                    <span className="px-2 py-0.5 rounded-full bg-blue-600 text-xs font-bold text-white">
                                        {selectedLabelIds.length}
                                    </span>
                                )}
                                <span className="text-xs font-normal text-gray-500">
                                    {labelStore.labels.length} total
                                </span>
                            </label>
                            {selectedLabelIds.length > 0 && (
                                <button
                                    type="button"
                                    onClick={() => setSelectedLabelIds([])}
                                    className="text-xs font-medium text-gray-400 hover:text-white transition-colors"
                                >
                                    Clear
                                </button>
                            )}
                        </div>

                        {labelStore.labels.length === 0 ? (
                            <p className="mt-4 text-sm text-gray-500 italic">No labels yet</p>
                        ) : (
                            <>
                                <div className="relative mt-3 shrink-0">
                                    <input
                                        type="text"
                                        placeholder="Search labels..."
                                        value={labelSearch}
                                        onChange={e => setLabelSearch(e.target.value)}
                                        className="w-full bg-gray-800 border border-gray-700 rounded-xl px-4 py-2.5 pr-10 text-base text-gray-100 placeholder-gray-500 focus:outline-none focus:ring-2 focus:ring-blue-500"
                                    />
                                    {labelSearch && (
                                        <button
                                            type="button"
                                            onClick={() => setLabelSearch("")}
                                            aria-label="Clear label search"
                                            className="absolute right-2.5 top-1/2 -translate-y-1/2 p-1 rounded-md text-gray-400 hover:text-white hover:bg-gray-700 transition-colors"
                                        >
                                            <X size={16} />
                                        </button>
                                    )}
                                </div>

                                <div className="flex-1 min-h-0 overflow-y-auto pr-1 mt-3">
                                    {hasMatches ? (
                                        <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-3 gap-2.5 content-start">
                                            {/* Selected labels always on top */}
                                            {selectedFiltered.map(label => (
                                                <label
                                                    key={label.id}
                                                    title={label.name}
                                                    className="flex items-center gap-3 cursor-pointer rounded-xl px-3.5 py-2.5 border bg-blue-900/25 border-blue-500/60 hover:bg-blue-900/35 transition-colors"
                                                >
                                                    <input
                                                        type="checkbox"
                                                        checked={true}
                                                        onChange={() => setSelectedLabelIds(prev => prev.filter(id => id !== label.id))}
                                                        className="w-4 h-4 shrink-0 rounded text-blue-600 bg-gray-700 border-gray-500 focus:ring-blue-500"
                                                    />
                                                    <span className="text-sm sm:text-base text-blue-200 font-medium truncate">
                                                        {label.name}
                                                    </span>
                                                </label>
                                            ))}
                                            {/* Unselected labels */}
                                            {unselectedFiltered.map(label => (
                                                <label
                                                    key={label.id}
                                                    title={label.name}
                                                    className="flex items-center gap-3 cursor-pointer group rounded-xl px-3.5 py-2.5 border bg-gray-800/50 border-gray-700/70 hover:bg-gray-800 hover:border-gray-600 transition-colors"
                                                >
                                                    <input
                                                        type="checkbox"
                                                        checked={false}
                                                        onChange={() => setSelectedLabelIds(prev => [...prev, label.id])}
                                                        className="w-4 h-4 shrink-0 rounded text-blue-600 bg-gray-700 border-gray-600 focus:ring-blue-500"
                                                    />
                                                    <span className="text-sm sm:text-base text-gray-200 group-hover:text-white transition-colors truncate">
                                                        {label.name}
                                                    </span>
                                                </label>
                                            ))}
                                        </div>
                                    ) : (
                                        <p className="text-sm text-gray-500 italic px-2 py-2">No labels match</p>
                                    )}
                                </div>
                            </>
                        )}
                    </div>
                </div>

                {/* Modal Footer */}
                <div className="px-6 py-3.5 border-t border-gray-800 bg-gray-950/60 flex items-center justify-between shrink-0">
                    <span className="text-xs sm:text-sm text-gray-400">
                        {selectedLabelIds.length === 0
                            ? 'Showing all labels'
                            : `${selectedLabelIds.length} label${selectedLabelIds.length === 1 ? '' : 's'} selected`}
                    </span>
                    <button
                        type="button"
                        onClick={closeSettings}
                        className="px-5 py-2 rounded-lg bg-blue-600 hover:bg-blue-500 text-white font-semibold text-sm transition-colors"
                    >
                        Done
                    </button>
                </div>
            </dialog>
        );
    })();

    if (error) {
        return (
            <>
                <div className="flex flex-col items-center justify-center h-[80vh] text-gray-400 text-center bg-gray-900 rounded-lg border border-gray-800">
                    <div className="max-w-md p-8">
                        <p className="text-xl font-bold text-gray-200 mb-4">No images found for these settings.</p>
                        <p className="text-sm mb-8">Try adjusting your filters or upload some new photos.</p>
                        
                        <div className="flex flex-col gap-4">
                            <button
                                onClick={() => { setStarredOnly(false); setSelectedLabelIds([]); }}
                                className="px-6 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-md transition-colors"
                            >
                                Clear All Filters
                            </button>
                        </div>
                    </div>
                </div>
                {settingsModal}
            </>
        );
    }

    if (!currentImage) {
        return (
            <>
                <div className="flex items-center justify-center h-[80vh] text-gray-400 bg-gray-900 rounded-lg">
                    <div className="text-center">
                        <p className="text-xl mb-2">Loading Presentation...</p>
                        <div className="w-8 h-8 border-4 border-blue-500 border-t-transparent rounded-full animate-spin mx-auto"></div>
                    </div>
                </div>
                {settingsModal}
            </>
        );
    }

    return (
        <>
        <div className={`relative w-full overflow-hidden ${uiStore.isFullscreen ? 'h-screen fixed top-0 left-0 z-50 bg-black' : 'h-[calc(100vh-100px)] bg-gray-900 rounded-lg shadow-2xl border border-gray-800'}`}>
            
            {/* Image Display */}
            <div className="absolute inset-0 flex items-center justify-center overflow-hidden bg-black">
                {currentImage.thumbnailUrl && (
                    <img 
                        key={currentImage.hash}
                        src={currentImage.thumbnailUrl} 
                        alt={currentImage.name}
                        onLoad={(e) => {
                            consecutiveErrorsRef.current = 0;
                            const img = e.currentTarget;
                            setOrientation(img.naturalWidth > img.naturalHeight ? 'landscape' : 'portrait');
                        }}
                        onError={() => {
                            consecutiveErrorsRef.current += 1;
                            if (consecutiveErrorsRef.current > 5) return;
                            logger.error(`Failed to load presentation image: ${currentImage.hash}`);
                            if (nextImage) {
                                setCurrentImage(nextImage);
                                setZoomDirection(Math.random() > 0.5 ? 'in' : 'out');
                                setNextImage(null);
                                setOpacity(1);
                                setTimeLeft(showTimeRef.current);
                                void fetchNext();
                            } else {
                                void (async () => {
                                    const replacement = await mediaStore.fetchRandomImage(starredOnly, selectedLabelIds);
                                    if (replacement) {
                                        setCurrentImage(replacement);
                                        setZoomDirection(Math.random() > 0.5 ? 'in' : 'out');
                                        setOpacity(1);
                                        setTimeLeft(showTimeRef.current);
                                    }
                                })();
                            }
                        }}
                        style={{
                            opacity,
                            animationDuration: zoomSpeed !== 'off' ? `${showTime}s` : undefined,
                            animationPlayState: isPaused ? 'paused' : 'running'
                        }}
                        className={`w-full h-full ${
                            orientation === 'landscape' ? 'object-cover' : 'object-contain'
                        } transition-opacity duration-1000 will-change-transform ${getZoomAnimationClass()}`}
                    />
                )}
            </div>

            {/* Info Overlay */}
            <div className={`absolute bottom-0 left-0 right-0 bg-gradient-to-t from-black/90 via-black/40 to-transparent p-8 text-white transition-all duration-700 pointer-events-none ${opacity === 1 && showInfo ? 'opacity-100 translate-y-0' : 'opacity-0 translate-y-10'}`}>
                <div className="flex justify-between items-end max-w-6xl mx-auto">
                    <div>
                        <div className="flex items-center gap-2 mb-2">
                            {currentImage.starred && <Star size={18} className="text-yellow-400 fill-yellow-400" />}
                            <h2 className="text-3xl font-bold">{currentImage.place || "Unknown Location"}</h2>
                        </div>
                        <p className="text-gray-300 text-lg">
                            {new Date(currentImage.created_at).toLocaleDateString(undefined, {
                                weekday: 'long',
                                year: 'numeric',
                                month: 'long',
                                day: 'numeric'
                            })}
                        </p>
                    </div>
                    <div className="text-right">
                        <div className="text-xs text-gray-400 uppercase tracking-widest mb-1">Next slide in</div>
                        <div className="text-4xl font-mono font-bold text-blue-400">{timeLeft}s</div>
                    </div>
                </div>
            </div>

            {/* Top Left: Time and Status */}
            <div className={`absolute top-0 left-0 p-8 bg-gradient-to-b from-black/70 to-transparent w-full flex justify-between items-start pointer-events-none transition-all duration-700 ${showInfo ? 'opacity-100 translate-y-0' : 'opacity-0 -translate-y-10'}`}>
                <div className="text-white drop-shadow-2xl">
                    <div className="text-6xl font-bold font-mono tracking-tighter">
                        {currentTime.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', hour12: false })}
                    </div>
                    <div className="text-lg font-medium opacity-90 mt-1">
                        {currentTime.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' })}
                    </div>
                </div>
            </div>

            {/* Controls Bar */}
            <div className="absolute top-6 right-6 flex gap-3 pointer-events-auto">
                <button 
                    onClick={() => setIsPaused(!isPaused)}
                    className="p-3 bg-black/40 hover:bg-black/60 rounded-full text-white backdrop-blur-md border border-white/10 transition-all active:scale-95"
                    title={isPaused ? "Resume" : "Pause"}
                >
                    {isPaused ? <Play size={24} fill="white" /> : <Pause size={24} fill="white" />}
                </button>
                <button 
                    onClick={() => setShowInfo(!showInfo)}
                    className={`p-3 rounded-full text-white backdrop-blur-md border transition-all active:scale-95 ${showInfo ? 'bg-indigo-600 border-indigo-400' : 'bg-black/40 hover:bg-black/60 border-white/10'}`}
                    title={showInfo ? "Hide Info" : "Show Info"}
                >
                    <Info size={24} />
                </button>
                <button 
                    ref={settingsBtnRef}
                    onClick={() => setShowSettings(!showSettings)}
                    className={`p-3 rounded-full text-white backdrop-blur-md border transition-all active:scale-95 ${showSettings ? 'bg-blue-600 border-blue-400' : 'bg-black/40 hover:bg-black/60 border-white/10'}`}
                    title="Presentation Settings"
                >
                    <Settings size={24} />
                </button>
                <button 
                    onClick={toggleFullscreen}
                    className="p-3 bg-black/40 hover:bg-black/60 rounded-full text-white backdrop-blur-md border border-white/10 transition-all active:scale-95"
                    title={uiStore.isFullscreen ? "Exit Fullscreen" : "Enter Fullscreen"}
                >
                    {uiStore.isFullscreen ? <Minimize2 size={24} /> : <Maximize2 size={24} />}
                </button>
            </div>

        </div>
        {settingsModal}
        </>
    );
});
