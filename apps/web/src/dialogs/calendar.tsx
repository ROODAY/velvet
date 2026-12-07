import dayjs, { type Dayjs } from "dayjs";
import { createContext, useContext } from "react";
import { DateCalendar } from "@mui/x-date-pickers/DateCalendar";
import { PickerDay, type PickerDayProps } from "@mui/x-date-pickers/PickerDay";

/** YYYY-MM-DD to the calendar's value (a local civil date; the app's tz only matters when a time is attached). */
const toDayjs = (ymd: string | null): Dayjs | null => (ymd ? dayjs(ymd) : null);
const fromDayjs = (d: Dayjs): string => d.format("YYYY-MM-DD");

/** A stable slot component (an inline arrow would remount the slot on every render). */
const NoSwitchViewButton = () => null;

/** The app's today (from the engine's clock and time zone); MUI's own "today" is the browser's `dayjs()`. */
const TodayContext = createContext("");

/** A day cell that rings the app's today, whatever the browser's clock says. */
function Day(props: PickerDayProps) {
  const today = useContext(TodayContext);
  return <PickerDay {...props} today={fromDayjs(props.day as Dayjs) === today} />;
}

/** `today` (YYYY-MM-DD) is the app's today: the ringed day, and the month shown when there is no value. */
type Props = { value: string | null; onChange(ymd: string): void; today: string };

/** A month grid: S M T W T F S, today ringed, the selection filled. */
export function Calendar({ value, onChange, today }: Props) {
  return (
    <TodayContext value={today}>
      <DateCalendar
        value={toDayjs(value)}
        referenceDate={dayjs(today)}
        onChange={(d) => d && onChange(fromDayjs(d))}
        showDaysOutsideCurrentMonth
        views={["day"]}
        slots={{ switchViewButton: NoSwitchViewButton, day: Day }}
        sx={{ width: 300, height: "auto", maxHeight: 340, "& .MuiDayCalendar-weekContainer .MuiPickersDay-dayOutsideMonth": { color: "text.disabled" } }}
      />
    </TodayContext>
  );
}
